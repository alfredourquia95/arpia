//! Muestreo de `/proc` para `proc/watch` (PLAN.md §11.6): snapshot completo y
//! deltas (upserts/removals) con CPU% y RSS opcionales.
//!
//! # Parsing de `/proc/<pid>/stat`
//!
//! El campo `comm` va entre paréntesis y **puede contener espacios y
//! paréntesis** (p. ej. `(kworker/0:1-events)` o `(my (weird) proc)`), así
//! que el parseo localiza el **primer** `(` y el **último** `)` y toma el
//! `comm` como el texto intermedio; los campos numéricos se parsean desde el
//! token posterior al `)` de cierre. En numeración base-1 de `stat`: field 3
//! es el character de estado, field 14 `utime` y field 15 `stime` (ticks).
//!
//! # Fórmula de `cpu_pct`
//!
//! Se guarda la muestra anterior por pid: `(utime+stime, Instant)`. En cada
//! ciclo:
//!
//! ```text
//! cpu_pct = delta_ticks / ticks_per_second / elapsed_secs * 100.0
//! ```
//!
//! - `delta_ticks` es la diferencia cruda de `utime+stime` entre muestras
//!   (con saturación: si el pid reutiliza contadores menores —reuso de pid
//!   tras wrap— se ignora el delta en vez de reportar un negativo absurdo).
//! - `elapsed_secs` viene de [`std::time::Instant`] (monotónico, immune a
//!   saltos del reloj de pared).
//! - `ticks_per_second` (USER_HZ) es 100 en todo Linux moderno; no hay API
//!   std portable para leerlo y `libc::sysconf(_SC_CLK_TCK)` rompería el
//!   objetivo musl-estático sin deps de plataforma, así que se fija la
//!   constante de facto de Linux y se documenta.
//! - El resultado es **relative-a-un-core**: un proceso con 2 hilos al 100%
//!   en 2 cores reporta ~200%. Es la convención de `top`/`ps` que espera la
//!   vista Tasks.
//! - Primera muestra de un pid → `cpu_pct: None` (no hay baseline).
//!
//! # Races
//!
//! `/proc/<pid>` puede desaparecer a mitad de la lectura (proceso que nace y
//! muere entre el `read_dir` y el `open`): se **salta en silencio**, es el
//! comportamiento normal del pseudo-filesystem.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use arpia_core::agent::{GuestMemory, ProcessInfo};

/// USER_HZ de facto en Linux (ver doc del módulo: no hay API std portable
/// para leerlo y no queremos deps de plataforma para el objetivo musl).
const TICKS_PER_SECOND: f64 = 100.0;

/// Baseline de CPU por pid: ticks crudos acumulados (`utime+stime`) y el
/// instante monotónico de la muestra.
#[derive(Debug, Clone, Copy)]
struct CpuBaseline {
    ticks: u64,
    at: Instant,
}

/// Estado entre muestras de una suscripción `proc/watch`.
#[derive(Debug, Default)]
pub(crate) struct Sampler {
    /// `(pid → (utime+stime, Instant))` de la muestra anterior, solo con
    /// `include_cpu`.
    cpu: HashMap<i32, CpuBaseline>,
    /// `ProcessInfo` de la muestra anterior, para decidir upserts por cambio
    /// de campo (estado, nombre, RSS…).
    last: HashMap<i32, ProcessInfo>,
}

/// Resultado de un ciclo de muestreo: procesos nuevos/cambiados y pids que
/// murieron.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Delta {
    /// Pids nuevos o con campos cambiados respecto a la muestra anterior.
    pub upserts: Vec<ProcessInfo>,
    /// Pids que ya no viven.
    pub removals: Vec<i32>,
}

impl Sampler {
    /// Vacía el baseline (al (re)configurar la suscripción: el primer ciclo
    /// vuelve a ser "primera muestra" → snapshot completo, `cpu_pct: None`).
    pub(crate) fn reset(&mut self) {
        self.cpu.clear();
        self.last.clear();
    }

    /// Primera emisión de una suscripción: tabla completa, sin deltas.
    pub(crate) fn snapshot(
        &mut self,
        proc_dir: &Path,
        include_cpu: bool,
        include_mem: bool,
    ) -> Vec<ProcessInfo> {
        self.reset();
        self.scan(proc_dir, include_cpu, include_mem).upserts
    }

    /// Ciclo periódico: compara la muestra viva contra la anterior.
    pub(crate) fn delta(&mut self, proc_dir: &Path, include_cpu: bool, include_mem: bool) -> Delta {
        self.scan(proc_dir, include_cpu, include_mem)
    }

    /// Lee `/proc`, construye un [`ProcessInfo`] por pid numérico y diffeó
    /// contra [`Sampler::last`]/[`Sampler::cpu`], actualizándolos al final.
    fn scan(&mut self, proc_dir: &Path, include_cpu: bool, include_mem: bool) -> Delta {
        let now = Instant::now();
        let mut current: HashMap<i32, ProcessInfo> = HashMap::new();
        let mut cpu_now: HashMap<i32, CpuBaseline> = HashMap::new();

        let Ok(entries) = std::fs::read_dir(proc_dir) else {
            // `/proc` ilegible: se trata como "sin procesos" sin tumbar el
            // watch (en Linux no ocurre; el path es inyectable para tests
            // futuros con dir falso).
            return Delta::default();
        };
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue; // entradas no numéricas (net, sys, …)
            };
            // Un solo read del stat: nombre+estado y, si hace falta CPU, los
            // ticks de la misma lectura (ver `read_stat`).
            let Some((info, ticks)) = read_stat(proc_dir, pid) else {
                continue; // /proc/<pid> desapareció a mitad de lectura: race
            };
            let mut info = info;
            if include_mem {
                info.mem_rss_kb = read_vm_rss_kb(proc_dir, pid);
            }
            if include_cpu {
                if let Some(prev) = self.cpu.get(&pid) {
                    let elapsed = now.duration_since(prev.at).as_secs_f64();
                    // Saturación: pid reutilizado con contadores menores no
                    // produce un negativo absurdo.
                    if ticks >= prev.ticks && elapsed > 0.0 {
                        let delta_ticks = (ticks - prev.ticks) as f64;
                        info.cpu_pct = Some(delta_ticks / TICKS_PER_SECOND / elapsed * 100.0);
                    }
                }
                cpu_now.insert(pid, CpuBaseline { ticks, at: now });
            }
            current.insert(pid, info);
        }

        let mut result = Delta::default();
        for (pid, info) in &current {
            match self.last.get(pid) {
                // Nuevo pid, o campos observados cambiaron (estado, nombre,
                // RSS, CPU%): upsert.
                None => result.upserts.push(info.clone()),
                Some(prev) if prev != info => result.upserts.push(info.clone()),
                Some(_) => {}
            }
        }
        for pid in self.last.keys() {
            if !current.contains_key(pid) {
                result.removals.push(*pid);
            }
        }

        self.last = current;
        self.cpu = cpu_now;
        result
    }
}

/// Carácter de estado de `/proc/<pid>/stat`; `None` = el pid ya no
/// existe en `/proc` (o el stat es irrecuperable). Lo usa `kill` para
/// verificar el destino tras entregar la señal (P1.4.4).
pub(crate) fn read_state(proc_dir: &Path, pid: i32) -> Option<char> {
    read_stat(proc_dir, pid).map(|(info, _)| info.state)
}

/// Construye el [`ProcessInfo`] base desde `/proc/<pid>/stat` (nombre,
/// estado) junto con `utime+stime` para el baseline de CPU. Devuelve `None`
/// si el pid ya no existe o el stat es irrecuperable (race normal, ver doc
/// del módulo).
fn read_stat(proc_dir: &Path, pid: i32) -> Option<(ProcessInfo, u64)> {
    let stat = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("stat")).ok()?;
    // comm entre el PRIMER '(' y el ÚLTIMO ')': comm puede traer espacios y
    // paréntesis (ver doc del módulo).
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close < open {
        return None;
    }
    let name = stat[open + 1..close].to_owned();
    // Tras el ')' vienen los campos separados por espacios: field 3 (estado,
    // base-1) es el token 0. P1.4.6: utime (field 14) y stime (field 15) son
    // los tokens 11 y 12; tras consumir el estado hay que saltar exactamente
    // 10 tokens (ppid…cmajflt, fields 4–13). Con `0..11` se comía utime y se
    // leía stime+cutime: quemadores user-mode reportaban ~0 % (medido con
    // `kill-lab`/cpu-burn: 0.0 % para un `while :; do :; done` al 94 %).
    let mut fields = stat[close + 1..].split_whitespace();
    let state = fields.next()?.chars().next()?;
    for _ in 0..10 {
        fields.next()?;
    }
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some((
        ProcessInfo {
            pid,
            name,
            state,
            cpu_pct: None,
            mem_rss_kb: None,
            mem_pss_kb: None,
        },
        utime + stime,
    ))
}

/// `VmRSS` de `/proc/<pid>/status` en KiB; `None` si el proceso murió o el
/// campo no existe (kernel mínimo).
fn read_vm_rss_kb(proc_dir: &Path, pid: i32) -> Option<u64> {
    let status = std::fs::read_to_string(proc_dir.join(pid.to_string()).join("status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            // Formato: `VmRSS:\t   1234 kB`.
            let kb = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb);
        }
    }
    None
}

/// Memoria del guest desde `/proc/meminfo` (P1.4.3): `MemTotal` y
/// `MemAvailable` en KiB. `None` si el archivo no se puede leer o le falta
/// alguno de los dos campos (kernel sin `MemAvailable`).
pub(crate) fn read_meminfo(proc_dir: &Path) -> Option<GuestMemory> {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).ok()?;
    let mut total_kb = None;
    let mut available_kb = None;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(kb) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
        else {
            continue;
        };
        match key {
            "MemTotal" => total_kb = Some(kb),
            "MemAvailable" => available_kb = Some(kb),
            _ => {}
        }
    }
    let total_kb = total_kb.filter(|&kb| kb > 0)?;
    let available_kb = available_kb?;
    Some(GuestMemory {
        total_kb,
        available_kb: available_kb.min(total_kb),
    })
}
