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

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Instant;

use arpia_core::agent::{GuestMemory, GuestStats, ProcessInfo};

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
    /// de campo (estado, nombre, RSS…) y detectar pids nuevos o `exec`
    /// (cambio de `comm`). Su `cmdline` va siempre vacía: el texto no se
    /// guarda ni se clona aquí; solo viaja en el upsert cuando el pid es
    /// nuevo o cambia su `comm`.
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
    ///
    /// El delta solo lleva `cmdline` cuando el pid es nuevo o cambió su
    /// `comm`; en el resto de upserts el campo viaja omitido (`None`) y el
    /// engine conserva la última copia conocida. Esto evita reenviar y
    /// reserializar hasta 512 B por proceso en cada tick de 500 ms.
    fn scan(&mut self, proc_dir: &Path, include_cpu: bool, include_mem: bool) -> Delta {
        let now = Instant::now();
        // Dimensionar con el tamaño de la muestra anterior evita las
        // reasignaciones de HashMap/Vec que se repetían en cada tick.
        let mut current: HashMap<i32, ProcessInfo> =
            HashMap::with_capacity(self.last.len().max(16));
        let mut cpu_now: HashMap<i32, CpuBaseline> = if include_cpu {
            HashMap::with_capacity(self.cpu.len().max(16))
        } else {
            HashMap::new()
        };
        let mut result = Delta {
            upserts: Vec::with_capacity(self.last.len()),
            removals: Vec::new(),
        };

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
            let Some((mut info, ticks)) = read_stat(proc_dir, pid) else {
                continue; // /proc/<pid> desapareció a mitad de lectura: race
            };
            if include_mem {
                info.mem_rss_kb = read_vm_rss_kb(proc_dir, pid);
            }

            // La cmdline solo se lee si el pid es nuevo o cambió su comm
            // (exec). Se envía como `Some("")` cuando no hay argv para que
            // el receptor distinga "vacía" de "campo omitido = sin cambio".
            let comm_changed = self
                .last
                .get(&pid)
                .is_none_or(|prev| prev.name != info.name);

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

            let changed = match self.last.get(&pid) {
                None => true,
                Some(prev) => prev != &info,
            };
            if changed {
                let mut wire = info.clone();
                if include_mem && comm_changed {
                    wire.cmdline = Some(read_cmdline(proc_dir, pid).unwrap_or_default());
                }
                result.upserts.push(wire);
            }
            current.insert(pid, info);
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
    // Token 0 tras el estado = field 4 (`ppid`); después 9 tokens
    // (pgrp…cmajflt, fields 5–13) hasta utime/stime (fields 14–15).
    let ppid: i32 = fields.next()?.parse().ok()?;
    for _ in 0..9 {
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
            ppid: Some(ppid),
            cmdline: None,
        },
        utime + stime,
    ))
}

/// `VmRSS` de `/proc/<pid>/status` en KiB; `None` si el proceso murió o el
/// campo no existe (kernel mínimo).
fn read_vm_rss_kb(proc_dir: &Path, pid: i32) -> Option<u64> {
    use std::io::BufRead;

    // `status` tiene ~20 líneas antes de `VmRSS`: se lee con BufReader y se
    // corta en cuanto aparece, sin cargar el archivo completo en un String
    // por proceso y por tick.
    let file = std::fs::File::open(proc_dir.join(pid.to_string()).join("status")).ok()?;
    let reader = std::io::BufReader::new(file);
    for line in reader.lines() {
        let line = line.ok()?;
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            // Formato: `VmRSS:\t   1234 kB`.
            let kb = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb);
        }
    }
    None
}

/// Línea de comando de `/proc/<pid>/cmdline`: bytes NUL → espacios, tope
/// 512 bytes (UTF-8 con reemplazo si hiciera falta). `None` si el proceso
/// murió o está vacío (hilo del kernel o sin argv).
fn read_cmdline(proc_dir: &Path, pid: i32) -> Option<String> {
    use std::io::Read;

    // Se leen como mucho 512 B del archivo (no el argv completo): `/proc`
    // permite leer una cmdline de hasta varios KiB y solo se muestra un
    // resumen.
    let file = std::fs::File::open(proc_dir.join(pid.to_string()).join("cmdline")).ok()?;
    let mut buffer = Vec::with_capacity(512);
    file.take(512).read_to_end(&mut buffer).ok()?;
    let bytes = buffer.as_slice();
    let mut line = String::new();
    for part in bytes.split(|byte| *byte == 0) {
        if part.is_empty() {
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&String::from_utf8_lossy(part));
    }
    let line = line.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_owned())
    }
}

/// Memoria del guest desde `/proc/meminfo` (P1.4.3): `MemTotal`,
/// `MemAvailable`, `SwapTotal` y `SwapFree` en KiB. `None` si el archivo
/// no se puede leer o le falta `MemTotal`/`MemAvailable` (kernel sin
/// `MemAvailable`).
pub(crate) fn read_meminfo(proc_dir: &Path) -> Option<GuestMemory> {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).ok()?;
    let mut total_kb = None;
    let mut available_kb = None;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;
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
            "SwapTotal" => swap_total_kb = kb,
            "SwapFree" => swap_free_kb = kb,
            _ => {}
        }
    }
    let total_kb = total_kb.filter(|&kb| kb > 0)?;
    let available_kb = available_kb?;
    Some(GuestMemory {
        total_kb,
        available_kb: available_kb.min(total_kb),
        swap_total_kb,
        swap_free_kb: swap_free_kb.min(swap_total_kb),
    })
}

/// Contadores crudos de CPU de una muestra de `/proc/stat`: `(busy,
/// total)` en ticks (total = suma de los primeros 8 campos; busy = total
/// − idle − iowait). El global `cpu` y cada `cpuN` se guardan por
/// separado.
#[derive(Debug, Default, PartialEq)]
struct SystemCounters {
    total: (u64, u64),
    cores: BTreeMap<u32, (u64, u64)>,
}

/// Estado entre muestras de las métricas globales del guest (panel de
/// recursos, Fase A). El CPU es un delta entre dos lecturas de
/// `/proc/stat`; el resto (load, frecuencia) se lee fresco en cada
/// muestra.
#[derive(Debug, Default)]
pub(crate) struct SystemSampler {
    prev: Option<SystemCounters>,
}

impl SystemSampler {
    /// Lee `/proc` y devuelve las métricas globales del guest. En la
    /// primera muestra `cpu_pct`/`per_core_pct` van vacíos (no hay
    /// baseline); desde la segunda son el % del intervalo.
    pub(crate) fn sample(&mut self, proc_dir: &Path) -> GuestStats {
        let now = read_cpu_counters(proc_dir);
        let (cpu_pct, per_core_pct) = match (&self.prev, &now) {
            (Some(prev), Some(now)) => delta_pcts(prev, now),
            _ => (None, Vec::new()),
        };
        let core_count = now.as_ref().map_or(0, |c| c.cores.len() as u32);
        self.prev = now;
        GuestStats {
            cpu_pct,
            per_core_pct,
            core_count,
            load_avg: read_loadavg(proc_dir),
            cpu_mhz: read_cpu_mhz(proc_dir),
        }
    }
}

/// `(busy, total)` del delta entre dos contadores, en % 0–100. `None` si
/// no hubo avance (contador reiniciado o muestra idéntica).
fn delta_pct(prev: (u64, u64), now: (u64, u64)) -> Option<f64> {
    let (prev_busy, prev_total) = prev;
    let (now_busy, now_total) = now;
    if now_total <= prev_total || now_busy < prev_busy {
        return None;
    }
    let d_total = (now_total - prev_total) as f64;
    let d_busy = (now_busy - prev_busy) as f64;
    if d_total <= 0.0 {
        return None;
    }
    Some((d_busy / d_total * 100.0).clamp(0.0, 100.0))
}

/// Delta global y por núcleo entre dos muestras de `/proc/stat`. El
/// vector por núcleo se devuelve vacío si algún núcleo no tiene delta
/// válido (hotplug): preferimos «sin lectura» a un 0 % engañoso.
fn delta_pcts(prev: &SystemCounters, now: &SystemCounters) -> (Option<f64>, Vec<f64>) {
    let cpu_pct = delta_pct(prev.total, now.total);
    let mut per_core = Vec::with_capacity(now.cores.len());
    let mut complete = !now.cores.is_empty();
    for (idx, now_counts) in &now.cores {
        match prev
            .cores
            .get(idx)
            .and_then(|prev_counts| delta_pct(*prev_counts, *now_counts))
        {
            Some(pct) => per_core.push(pct),
            None => {
                complete = false;
                break;
            }
        }
    }
    if !complete {
        per_core.clear();
    }
    (cpu_pct, per_core)
}

/// Lee `/proc/stat` y devuelve los contadores global (`cpu`) y por
/// núcleo (`cpuN`). Los primeros 8 campos (user…steal) suman el total;
/// idle + iowait es ocioso. `guest`/`guest_nice` se omiten porque el
/// kernel ya los cuenta en user/nice.
fn read_cpu_counters(proc_dir: &Path) -> Option<SystemCounters> {
    let text = std::fs::read_to_string(proc_dir.join("stat")).ok()?;
    let mut total = None;
    let mut cores = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else {
            continue;
        };
        let Some(fields) = parts
            .take(8)
            .map(|v| v.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()
        else {
            continue;
        };
        if fields.len() < 4 {
            continue;
        }
        let total_all: u64 = fields.iter().sum();
        let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
        let busy = total_all.saturating_sub(idle);
        if label == "cpu" {
            total = Some((busy, total_all));
        } else if let Some(idx) = label
            .strip_prefix("cpu")
            .and_then(|n| n.parse::<u32>().ok())
        {
            cores.insert(idx, (busy, total_all));
        }
    }
    Some(SystemCounters {
        total: total?,
        cores,
    })
}

/// Parsea un número decimal de `/proc` aceptando coma o punto: algunos
/// kernels/locales imprimen `loadavg`/`cpu MHz` con coma (`6,30`).
fn parse_decimal(text: &str) -> Option<f64> {
    let normalized = text.trim().replace(',', ".");
    let value = normalized.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

/// `[load1, load5, load15]` de `/proc/loadavg`; `None` si no se puede
/// leer o los tres números no son finitos.
fn read_loadavg(proc_dir: &Path) -> Option<[f64; 3]> {
    let text = std::fs::read_to_string(proc_dir.join("loadavg")).ok()?;
    let mut nums = text
        .split_whitespace()
        .take(3)
        .map(parse_decimal)
        .collect::<Option<Vec<f64>>>()?;
    if nums.len() != 3 {
        return None;
    }
    Some([nums.remove(0), nums.remove(0), nums.remove(0)])
}

/// Frecuencia media actual de los núcleos en MHz: `cpu MHz` de
/// `/proc/cpuinfo` y, si no está, `cpufreq/scaling_cur_freq` de
/// `/sys/devices/system/cpu/cpu*/` (kHz → MHz). Best-effort: en Android
/// el sysfs suele estar denegado y devuelve `None`.
fn read_cpu_mhz(proc_dir: &Path) -> Option<f64> {
    let mut values = Vec::new();
    if let Ok(text) = std::fs::read_to_string(proc_dir.join("cpuinfo")) {
        for line in text.lines() {
            let Some((key, rest)) = line.split_once(':') else {
                continue;
            };
            if key.trim() == "cpu MHz"
                && let Some(mhz) = parse_decimal(rest)
                && mhz > 0.0
            {
                values.push(mhz);
            }
        }
    }
    if values.is_empty()
        && let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu")
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(suffix) = name.strip_prefix("cpu") else {
                continue;
            };
            if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(entry.path().join("cpufreq/scaling_cur_freq"))
                && let Ok(khz) = text.trim().parse::<f64>()
                && khz.is_finite()
                && khz > 0.0
            {
                values.push(khz / 1000.0);
            }
        }
    }
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f64>() / values.len() as f64)
}
