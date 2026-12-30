# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo), a `proyecto-arpia.txt` (fuente de verdad) y a `FUTURO.md` (futuras implementaciones aún no comprometidas).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## En progreso (2026-12-30): temperatura del dispositivo (rama `feat/panel-recursos`)

- Plan del socio revisado contra el repo: `nsh-hwinfo 0.11.1` no existe (real
  `0.1.1`, envuelve `hwif`, sin `SensorsInfo`/`thermal_zones`), `"application":
  true` no existe en `Capabilities` de NSH y SELinux bloquea
  `/sys/class/thermal` y `/sys/class/power_supply` en el dominio de la app
  (EACCES). El respaldo sysfs del plan no corre en el dominio app.
- Implementado: `engine/src/services/host_android.rs` (solo Android):
  `AThermalManager` vía `dlopen(libandroid.so)` (estado + presión térmica) y
  `BatteryManager` vía JNI con `ndk-context` (temperatura en décimas de °C,
  nivel y voltaje). `host_probe.rs` mantiene sysfs como fuente principal y usa
  esos datos como respaldo (`ThermalSnapshot::reading_c/level`); la UI térmica
  muestra lectura, fuente y estado Android; `arpia-inspect host-thermal` es el
  oráculo (JSON + `--save`).
- Medido: `arpia-inspect host-thermal` en host → 0 zonas, sin batería, nota de
  permiso denegado (`metrics/proceso-20261230.jsonl`); el engine compila para
  `aarch64-linux-android` con la ruta JNI/AThermal.
- **Medido en tablet (build 87, run `52666691288`)**: el respaldo Android
  funciona — `BatteryManager` devolvió batería 78 % / Discharging / 33.0 °C /
  4.066 V y `AThermalManager` estado `nominal`, presión térmica 0.000 (el NDK
  define 1.0 = severo, 0.0 = lejos; la etiqueta «margen 0 %» del primer build
  estaba invertida y se corrigió a «presión térmica a 10 s», campo
  `android_thermal_pressure`). Sysfs sigue denegado por SELinux (0 zonas).
- Siguiente paso concreto: nuevo push a la rama (etiqueta corregida) → artifact
  `arpia-apk-arm64-v8a` → confirmar en tablet la línea «presión térmica»; si
  pasa, abrir PR actualizando `MAPA.md` y el ledger.

## Estado actual (2026-12-28): **fase laboratorio — APK de preview por push**

- **Flujo activo**: push a cualquier rama → `build (arm64-v8a)` sube el artifact
  `arpia-apk-arm64-v8a` con `versionName 0.1.0-lab.<run_number>` y
  `versionCode=<run_number>` (instala como update; build info con commit+SHA).
  **No hace falta abrir PR para ver un cambio en tablet**: se itera con más
  pushes y el PR se abre cuando el APK ya pasó la tablet. En cada iteración
  basta commit+push (sin actualizar ledger/MAPA/TRABAJO ni correr pre-pr); eso
  se hace al abrir el PR de integración. No hay trigger
  `pull_request`: el run push del HEAD es el check requerido de main. Un push
  nuevo cancela el run anterior de la misma rama; `main` no se cancela y
  reconstruye en segundo plano (referencia + siembra la caché por defecto).
- **Release/tag en pausa** hasta que el socio declare MVP estable (decisión
  2026-12-27). `v0.1.0` queda como primer release de referencia; `1.0.0` se
  reserva para el MVP usable.
- **Medido** (`metrics/proceso-20261227.jsonl`):
  - Frío `52126646920` ✓ 10m50s (job 642s; `libnsh.so` 6m31s; sccache 0 hits /
    785 misses Rust; guardó `sccache-v1-lab-74f9f8b…`).
  - Caliente `52128532126` ✓ 2m54s (job 174s; sccache 935/942 = 100%,
    0 misses; package 122s: host 31s + `libnsh.so` 1m13s + APK 7s); repetido
    en HEAD `52129955684` ✓ 2m52s.
  - `main` tras merge (`b98900f`, run `52130626244`) ✓ 11m52s (job 704s;
    host 2m47s + `libnsh.so` 7m40s; 0 hits / 785 misses Rust) y guardó
    809 MB en `sccache-v1-lab-…` de `refs/heads/main`: siembra la caché
    compartida.
  - Cruce `main`→rama (`8d15da8`, run `52202525214`) ✓ 2m50s (job 163s;
    sccache 935/942 = 100%, 0 misses; restore 8s; package 102s) —
    `metrics/proceso-20261228.jsonl`.
- **Causas raíz corregidas** (detalle en `MAPA.md` §5): `Swatinem/rust-cache`
  con `.nsh/rust` corría antes de que NSH cree el workspace (cache ~1 KB);
  perfil `runner` de NSH heredaba LTO fat/1 CGU (sccache no rendía); el trigger
  `pull_request` duplicaba el build del push; `nsh package` acepta
  `--app-version/--build` y el CI versiona con el run number sin tocar
  `nsh.json`.
- **PR de este cambio**: #10 mergeado squash (`b98900f`); rama
  `chore/ci-laboratorio` borrada. Historial del día:
  [`docs/historial/2026-12-27-proceso-release.md`](docs/historial/2026-12-27-proceso-release.md)
  (proceso, v1.0.0 retirado y v0.1.0).
- **Entregado y aprobado en tablet (2026-12-28)** — rama
  `feat/recursos-monitor` (PR de integración): sección **Recursos** con el
  monitor de NSH 0.11.1, **P1.4.3** memoria del guest en Procesos
  (`GuestMemory`: `MemTotal`/`MemAvailable`), rail adaptativo Regular↔Compact,
  `ui::meter` (`ring_gauge` + barra con gradiente) y fix del asset embebido
  del agente (`read_meminfo` faltaba; gate `scripts/check-agent-asset.sh`).
  APK validado: run `52299183647` (artifact `arpia-apk-arm64-v8a`); ledger
  `metrics/recursos-20261228.jsonl`. El socio: «cumple lo que promete».

## Plan aprobado (2026-12-28) — Fase A: «Panel de recursos»

Sustituye las secciones Procesos y Recursos por una sola **Panel de recursos**
(rail: Terminal · Panel de recursos · Diagnóstico). Diseño «cristal fresco»
sobre Arpía Midnight: tokens `chart-1..5` (aqua/sky/violeta/menta/coral),
`glass`/`glass-sub` como translucidez + hairline specular + fondo ambiental
suave (sin blur de fondo: `BackdropMaterial` es solo iOS); cristal solo en
resumen y rail, tabla de procesos sobre `card` plana.

- **Datos (una fuente, mismo tick de 500 ms):** `GuestStats` opcional en
  protocolo (compat `serde(default)`): CPU total + por núcleo desde
  `/proc/stat` (deltas), load 1/5/15 (`/proc/loadavg`), swap
  (`/proc/meminfo`), MHz opcional (`/proc/cpuinfo`/cpufreq). Agente →
  `ProcessTable.stats` → `arpia-inspect`.
- **Resumen (tarjetas glass):** CPU (anillo + % + núcleos + MHz + load),
  Memoria guest (anillo + disponible/total + barra apilada), Interfaz
  (`perf_stats()`: FPS/Hz/descartados/memoria Arpía), Núcleos (barras por
  core).
- **Procesos clasificados:** agregado por clase (App/Daemon/uProot/Guest:
  nº · CPU% · MB), filtro por chips, orden CPU↓/RAM↓/nombre, barras CPU y RAM
  con degradado por token de clase, mismas reglas de kill (dos toques, solo
  Guest vivos ≠ pid 1).
- **Adaptativo/reactivo:** Regular ≥600 pt (rail lateral, resumen 2×2, tabla
  completa) vs Compact (tab bar, una columna, filas de 2 líneas, chips con
  scroll, objetivos ≥44 pt); `fontScale()` sin alturas fijas; señales/memos
  derivadas, filas estables por PID, medidores con `AnimatedValue`/`scale_x`,
  textos sin animar, pausa de feed/monitor/shader fuera de pantalla y con
  reduced motion; estado sin conexión con últimos valores atenuados.
- **Fase B (después):** sparklines 30–60 s, fila expandible (ppid/cmdline),
  glow shader opcional con fallback estático.

**Siguiente paso del proyecto:** implementar Fase A del Panel de recursos en
rama nueva `feat/panel-recursos` (tras integrar `feat/recursos-monitor`);
después push → artifact → tablet → iterar → PR. P1.4.4–P1.4.7 y Files siguen
en PLAN.md/FUTURO.md. Para cualquier cambio de UI: rama → push → artifact →
tablet → iterar → PR cuando apruebe.

### Notas operativas de la fase laboratorio

- Si se cambia el perfil lab o los flags de compilación, subir la época
  `SCCACHE_CACHE` del workflow: `actions/cache` no re-guarda si la clave
  primaria ya existe. La caché de `main` la ven todas las ramas; las cachés de
  rama no se ven entre sí.
- `nsh test` solo corre en tags (`release-checks`, en pausa). Al reanudar
  release: `App.test.tsx` debe reflejar textos de `src/welcome.rs` y
  `nsh update-manifest` exige `"updater"` en `nsh.json` (no existe aún).
- Regla de la protección de main: el contexto requerido es exactamente
  `build (arm64-v8a)`; un job con matrix lleva sufijo. Nunca `--admin` dos
  veces por la misma causa.
- `[skip ci]` omite nativamente el run de push (ramas y tags; 0 runs); no
  taggear commits con `[skip ci]`. El comentario del workflow ya refleja ese
  comportamiento (ver AGENTS.md). **Squash merge**: copia los mensajes de los
  commits de la rama al commit de `main`; si alguno contiene `[skip ci]`,
  GitHub omite el run de `main` (PR #11, 2026-12-28; remedio manual:
  `gh workflow run build-android.yml --ref main`).
- Historial de fases anteriores: nsh 0.11.1 / metodología en
  [`docs/historial/2026-12-24-a-2026-12-26.md`](docs/historial/2026-12-24-a-2026-12-26.md)
  y P1.5.x/P1.4.x en
  [`docs/historial/hasta-2026-12-23.md`](docs/historial/hasta-2026-12-23.md).
