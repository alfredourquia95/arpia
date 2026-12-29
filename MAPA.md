# MAPA.md — Grafo del proyecto Arpía

Índice de navegación vivo: para ir directo a dónde tocar sin releer el repo
entero (ahorro de tokens y tiempo de cualquier agente). **Regla: todo PR que
mueva, agregue o quite funcionalidad actualiza este mapa** (ítem del
checklist del PR). Última actualización: 2026-12-28 (P1.4.3: memoria del guest
en Procesos, rail adaptativo Regular↔Compact y medidores `ring_gauge`/barra con
gradiente; verificado contra los doc-comments `//!` reales).

## 1. Topografía

Regla de dependencia (inward): `app → engine → core`. `core` y `engine` no
dependen de NSH (PLAN.md §2/§4). `nsh/` es un checkout vendor (gitignored).

```mermaid
graph TD
  subgraph "Android (host)"
    APP["src/ — UI NSH (nsh-app-arpia)"]
    ENGINE["engine/ — services + infra"]
    CORE["core/ — dominio y puertos"]
  end
  subgraph "uProot (guest Ubuntu)"
    AGENT["agent/ — arpia-agent (daemon stdio)"]
    PROCF["/proc del guest"]
  end
  APP --> ENGINE --> CORE
  ENGINE -- "RPC framing estilo LSP por pipes" --> AGENT
  AGENT --> PROCF
  ENGINE -- "spawn + libuproot.so (W^X)" --> UP[("uproot")]
  UP --> AGENT
  ENGINE -- "assets: uproot-aarch64, arpia-agent-aarch64" --> STORE[("store en host")]
```

## 2. Mapa de módulos

### `src/` — UI (crate `nsh-app-arpia`; raíz `App` = `src/lib.rs:58`)

| Archivo | Responsabilidad |
|---|---|
| `main.rs` | Entrada: plataforma (nsh_platform_linux/macos/windows) y arranque del app |
| `lib.rs` | `App()` — elemento raíz, composición de paneles |
| `panel.rs` | `MainPanel`: rail (Terminal, Procesos, Diagnóstico, Recursos) + área de trabajo + tira de estado/acciones; **adaptativo** por `horizontal_size_class()`: lateral de 200 pt en Regular, barra inferior de tabs (56 pt) en Compact (< 600 pt) |
| `processes.rs` | Tabla de procesos: filas, ✕ de dos toques (armado→confirmación), feed de kills; tira «Memoria del guest» (anillo `ring_gauge` + disponibles/total de `/proc/meminfo`, P1.4.3); columnas y gaps adaptativos en Compact |
| `terminal.rs` | Terminal embebido (sesión PTY vía engine) |
| `bridge.rs` | Puente UI↔engine (patrón qrush-bridge): hilos en background producen `BridgeEvent`s en canal acotado; la UI los proyecta a señales |
| `store.rs` | `AppStore`: estado de la UI (struct `Copy` de señales) |
| `spike.rs` | Cruce UI de los pasos de entorno; toda la lógica vive en `EnvService` |
| `welcome.rs` | `WelcomeView`: landing (identidad, propuestas de valor, Iniciar) |
| `diagnostics.rs` | Sección de diagnóstico: 5 checks sobre el store y el wiring del agente |
| `resources.rs` | Sección Recursos: monitor de rendimiento de NSH 0.11.1 (`perf_stats()`: FPS, refresco, frames descartados, memoria de Arpía) |
| `ui/` | Controles own-style sobre `nsh/base`: badge, button (incluye `ButtonSize::Tab`), card, icon, input, meter (`progress_bar` con gradiente + `ring_gauge` canvas animado), status |

### `core/` — dominio (sin NSH, sin I/O concreta)

| Archivo | Responsabilidad |
|---|---|
| `ports.rs` | Puertos (traits): `ExecPort`, `ProjectScaffoldPort`, `PtyPort`, `PtySession` |
| `agent.rs` | Protocolo `arpia-agent` v1: tipos de mensaje (`GuestMemory` opcional en `ProcSnapshot`/`ProcDelta`, P1.4.3) y framing estilo LSP (8 MiB cap) compartidos con el cliente del engine |
| `model.rs` | Modelo de dominio (filas de proceso, resúmenes de proyecto…) |
| `events.rs` | Vocabulario de eventos del dominio: comandos entran por puertos, `DomainEvent`s salen y el bridge NSH los proyecta a señales (snapshots en `tests/`) |
| `path_resolver.rs` | Rutas lógicas del guest ↔ rutas físicas de Android (PLAN.md §11.1) |
| `store.rs` | Store de Arpía: manifest, compatibility key, layout y limpieza de caché (§11.4) |
| `error.rs` | `CoreError` / `CoreResult` |

### `engine/` — services (casos de uso) + infra (adaptadores)

| Zona | Responsabilidad |
|---|---|
| `services/proc_feed.rs` | Feed de procesos: `proc_kill` con ack; consume el watch del agente (`ProcessTable.memory` = última `GuestMemory`) |
| `services/terminal.rs` | Sesiones PTY para el terminal de la UI |
| `services/project.rs` | Proyectos: crear/abrir/scaffold |
| `services/env.rs` | Ciclo de vida del entorno: bootstrap on-demand y prueba de dispositivo |
| `services/diagnostics.rs` | Diagnósticos (usa `AgentClient`) |
| `infra/container.rs` | Contenedor uProot: spawn, workdir del guest, ciclo de vida |
| `infra/uproot.rs` | Adaptador uProot (asset `engine/assets/uproot-<arch>` → `libuproot.so` del APK) |
| `infra/pipe.rs` | Pipes host↔guest: transporte del RPC framed |
| `infra/agent.rs` | Cliente del agente sobre pipes (`AgentClient`) |
| `infra/agent_asset.rs` | Binario del agente embebido (solo aarch64) → store |
| `infra/distro.rs` | Rootfs Ubuntu: extracción + `UBUNTU_READY_MARKER` |
| `infra/fetch.rs` | Descargas (ureq) + extracción tar.gz |
| `infra/toolchain.rs` | CLI NSH del guest: `NSH_CLI_VERSION` + URLs + SHA-256 del release |
| `infra/process.rs` | Adaptador de procesos del host (`tokio::process`; lo usa `arpia-dev`) |
| `infra/pty.rs` | Adaptador PTY nativo del host |
| `infra/fake.rs` | Fakes in-memory: la referencia de contrato contra la que se mide cada adaptador real (PLAN.md §5) |
| `infra/layout.rs` | Archivos que garantiza el scaffold; compartido por fake, adaptador uProot y suites de contrato |
| `infra/store_layout.rs` | Mecánica host del store: layout, `manifest.json`, perfil del guest (§11.4) |
| `bin/arpia-inspect.rs` | **Oráculo headless / GUI sin GUI**: reemplaza a la interfaz para medir datos reales (kill-lab, queue-lab, cpu-burn, watch, host-cpu, host-sysinfo lab, daemon raw por stdio) |
| `bin/arpia-dev.rs` | Ayudante de desarrollo en la máquina dev |

### `agent/` — daemon dentro del guest (binario `arpia-agent`, asset aarch64)

| Archivo | Responsabilidad |
|---|---|
| `main.rs` / `lib.rs` | Servidor stdio: loop RPC framed (hello_ack, proc/watch, exec, kill) |
| `identity.rs` | Identidad del rootfs para el `hello_ack`: `rootfs_id` y `compatibility_key` desde `/etc/os-release` |
| `procfs.rs` | Parseo de `/proc`: `stat` (CPU% — saltar **10** tras el token de estado, fix P1.4.6), `status`/`statm` (RSS), `meminfo` (`MemTotal`/`MemAvailable` → `GuestMemory`, P1.4.3) |
| `watch.rs` | `proc/watch`: cola acotada con conflation de deltas (fix P1.5.1) |
| `kill.rs` | `kill` con escalada SIGTERM→SIGKILL (guard `sig != SIGKILL`, fix P1.4.5) |
| `exec.rs` | `exec` con timeout que mata el **grupo de procesos** (`process_group` + kill al pgid) |

### Raíz y soporte

| Archivo/dir | Qué es |
|---|---|
| `nsh.json` | Manifiesto del app: id, **`build`** (solo builds locales; CI fija el versionCode con el run number), `root: App`, theme |
| `theme.json` | Tema visual (tokens) |
| `Cargo.toml` | Workspace: raíz (`nsh-app-arpia`) + members `core`, `engine`, `agent`; `nsh/` excluido |
| `patches/nsh-ime.patch` | Fix IME del nsh vendor (marker: `Rewrite vs reset`); quitar cuando upstream arregle |
| `nsh/` | Checkout longbridge/nsh v0.11.1 (`9b9260c`) + parche — **gitignored; `bash scripts/fetch-nsh.sh` lo reconstruye** (mismo tarball + SHA-256 que el CI) |
| `scripts/fetch-nsh.sh` | Materializa `nsh/` reproducible: tarball del tag + SHA-256 de `NSH_SRC_SHA256` + `patches/nsh-ime.patch` + marker; idempotente y usado por el CI |
| `scripts/validate-fast.sh` | Gate local: rutas de MAPA+AGENTS + coherencia versión NSH + frescura del asset del agente + fmt con `-p` explícito + clippy `-D warnings` + tests/snapshots (sin `cargo check` redundante) |
| `scripts/check-map-paths.py` | Verifica que las rutas citadas en `MAPA.md` y `AGENTS.md` existan (lo llama validate-fast; rojo = doc obsoleto) |
| `scripts/check-nsh-version.sh` | Cruza la versión NSH en toolchain.rs, Cargo.toml, Cargo.lock, workflow y checkout local (gate, sin red; rojo = bump a medias) |
| `scripts/check-agent-asset.sh` | Verifica que `engine/assets/arpia-agent-aarch64` esté al día con `agent/` y `core/` (gate, sin red; rojo = asset viejo en el APK) |
| `scripts/pre-pr.sh` | Gate pre-PR: rama al día con main, recordatorio ledger/TRABAJO y validate-fast |
| `scripts/check-ime-patch.sh` | Disparador de la deuda B.1: ¿el parche IME sigue haciendo falta? Sale 0=faalta, 2=upstream movió `nsh/crates/nsh-base/src/term/`, 3=no se pudo decidir. **Fuera del gate** (necesita red) |
| `scripts/build-agent-asset.sh` | Construye `engine/assets/arpia-agent-aarch64` |
| `scripts/smoke/` | Escenarios de smoke; suite canónica T3 (kill/pipes/framing/contenedor): `bash scripts/smoke/run.sh` |
| `metrics/` | Ledgers `.jsonl`: 1 fila = 1 resultado medible |
| `docs/adr/` | Decisiones irreversibles (ADR-0001 = flujo git) |
| `BACKLOG.md` | Deuda conocida **con disparador comprobable** (B.1 parche IME, B.2 AAB para Play). Sin disparador no entra |
| `.github/workflows/build-android.yml` | CI de laboratorio: push a cualquier rama → APK preview (sin PR ni trigger `pull_request`; el run push del HEAD es el check requerido); main reconstruye en segundo plano; tags solo si se reanuda release (`release-checks` + GitHub Release); sccache por contenido (lab sin LTO, release con LTO); NSH verificado por SHA-256; `[skip ci]` lo omite GitHub nativamente (condición job-level redundante; no taggear commits con skip) |
| `.github/pull_request_template.md` | Checklist del PR partido por nivel (T1/T2/T3) |

## 3. "Toco X → voy a Y"

| Quiero cambiar… | Voy a… |
|---|---|
| Tabla de procesos / ✕ / métricas | `src/processes.rs` → `engine/src/services/proc_feed.rs` → `core/src/agent.rs` |
| Señal de kill / escalada | `agent/src/kill.rs` + escenario kill-lab en `engine/src/bin/arpia-inspect.rs` |
| CPU% medido | `agent/src/procfs.rs` (stat: saltar 10) + cpu-burn en `arpia-inspect` |
| RAM / memoria | `agent/src/procfs.rs` (status/statm RSS + meminfo `MemTotal`/`MemAvailable`) → `watch.rs`/`proc_feed.rs` (`GuestMemory`) → `src/processes.rs` (tira Memoria del guest, P1.4.3) |
| Cola/ancho de banda de frames | `agent/src/watch.rs` (cola acotada) + queue-lab en `arpia-inspect` |
| Terminal (PTY) | `src/terminal.rs` → `engine/src/services/terminal.rs` → `engine/src/infra/pty.rs` |
| uProot / contenedor | `engine/src/infra/container.rs`, `infra/uproot.rs` + assets en `engine/assets/` |
| Rootfs Ubuntu | `engine/src/infra/distro.rs` (marker) + `infra/fetch.rs` |
| Toolchain del guest (CLI NSH) | `engine/src/infra/toolchain.rs` (versión + URLs + SHA-256 del release) |
| Versión de nsh | 5 superficies: `Cargo.toml`, `Cargo.lock`, `toolchain.rs`, `build-android.yml` (env `NSH_VERSION` + hashes), checkout `nsh/` (con `patches/`); `scripts/check-nsh-version.sh` verifica la coherencia (gate) |
| Paneles / componentes visuales | `src/panel.rs`, `src/ui/`, `theme.json` — seguir `nsh-design-guides` |
| Medidores / gauges | `src/ui/meter.rs` (`progress_bar` gradiente CSS + `ring_gauge` canvas con `AnimatedValue`); tokens de motion del `theme.json` |
| Framing RPC host↔guest | `core/src/agent.rs` (read/write_frame, cap 8 MiB) |
| Eventos de dominio / señales UI | `core/src/events.rs` → `src/bridge.rs` → señales en `src/store.rs` |
| CI / APK / release | `.github/workflows/build-android.yml` (push a rama → preview APK; `vX.Y.Z` → `release-checks` + GitHub Release, en pausa hasta MVP) |
| Icono de la app / splash | `nsh.json` (claves `icon`, `launchScreen`) — la mecánica está en §5 "trampas" |
| Gate local / pre-PR | `scripts/validate-fast.sh`, `scripts/pre-pr.sh` |

## 4. Flujo de datos en runtime

1. **UI ← engine**: hilos en background (`src/bridge.rs`) producen
   `BridgeEvent`s en canal acotado; la UI los proyecta a señales (`src/store.rs`).
2. **Comandos UI → engine**: paneles llaman services (`proc_feed`, `terminal`,
   `env`, `project`) vía el bridge.
3. **engine → guest**: `AgentClient` (`core/src/agent.rs` + `engine/src/infra/agent.rs`)
   framea RPC estilo LSP por pipes (`infra/pipe.rs`) hacia el daemon dentro de
   uProot (`infra/container.rs` spawnea con `libuproot.so` inyectada en el APK).
4. **Guest**: `arpia-agent` lee `/proc`, ejecuta `exec` (mata el grupo al
   vencer el timeout) y `kill` (escalada SIGTERM→SIGKILL); responde frames.
5. **Regreso**: `watch.rs` emite deltas con cola acotada + conflation (P1.5.1)
   → `ProcFeed` → bridge → filas de la UI.
6. **Aceptación**: push a la rama → artifact `arpia-apk-arm64-v8a` (preview
   `0.1.0-lab.<run>`, con build info commit+SHA) → tablet side-load →
   iterar con más pushes; aprobado → PR + squash a main → TRABAJO.md + ledger.

## 5. trampas verificadas (no re-aprender)

- **Iconos de launcher (NSH)**: la clave `icon` de `nsh.json` se resuelve por
  plataforma (`macos`, `windows`, `linux`, `ios`, `android`, `web`); lo que no
  se declara, no recibe icono. En Android hay dos formas: una **imagen simple**
  (NSH la reduce a un único PNG de 192 px en `mipmap-xxxhdpi`) o un **objeto
  adaptativo** `{foreground, background, monochrome}`. Del adaptativo NSH
  fabrica **las 5 densidades él solo** (108/162/216/324/432 px) más
  `ic_launcher.xml` e `ic_launcher_round.xml`: hace falta **una** fuente, el
  resto sobra. Lienzo de 108 dp, zona segura 72 dp, arte dentro del círculo
  central de 66 dp (radio 30.6% del lienzo; el borde geométrico duro es 33.3% —
  círculo inscrito en los 72 dp). El reescalado **estira sin conservar la
  proporción**, así que la fuente tiene que ser cuadrada. `foreground` y
  `monochrome` deben ir **a la misma escala** o el icono temático de Android 13+
  sale chico mientras el normal va grande.
- **No volcar un set completo de recursos Android (mipmaps + XML) en el repo
  junto a la clave `icon`**: produce **dos** definiciones de `ic_launcher` que
  colisionan en el mismo `aapt2 link`. O se dejan los recursos a NSH
  (recomendado) o se sirven a mano, nunca ambas.
- `cargo build` pelado NO recompila los bins del engine: usar `--workspace`.
- `validate-fast.sh` exige fmt con `-p <pkg>` explícito: `--all` desciende a
  `nsh/` (código upstream formateado con nightly, el fmt estable lo marca).
- Un APK recién instalado puede no mostrar el cambio hasta **reinstalar** en
  la tablet (así se vio "roto" el fix IME la primera vez).
- `nsh package` exige que todas las deps `nsh-*` por path estén dentro de un
  checkout: no sirve vendor + `[patch.crates-io]` (falló en CI, run 51849395014).
- El LMK de Android puede matar jcode (y la sesión) durante builds: `jobs=4`
  global + `debug=1` achatan picos; `dmesg` es ilegible desde el guest, las
  muertes del LMK se infieren, nunca se prueban.
- El proot anidado de esta VM bloquea el guest con abort SIGPIPE (TRABAJO.md
  P1.4.0): `arpia-inspect guest` lo detecta (`PROOT_TMP_DIR`/`PROOT_LOADER` o
  `libproot-loader` en `/proc/self/maps`) y falla rápido con el remedio;
  `PipeSession` conserva las últimas 40 líneas de stderr del guest y las
  incluye en el error y en `daemon_stderr_tail`. Para medir sin uProot:
  `daemon`, `sim` y `host-cpu --guest` hablan con el agente real host-direct
  (mismos frames).
- NSH 0.11.1 está en crates.io y `nsh package` acepta deps de registry o git
  (`Nsh::Registry`/`Nsh::Git`, crates.rs), pero el parche IME obliga a una
  fuente parcheada: hoy path al vendor `nsh/` (fetch determinista); para un
  entorno limpio sin checkout local haría falta un fork de NSH con el parche
  pineado por `rev` (decisión externa pendiente).
- `[skip ci]` en el commit omite el run `push` de GitHub nativamente (verificado
  2026-12-27: `c7f346b`/`ad5d954` → 0 runs); la condición job-level del
  workflow es redundante y su comentario ya refleja el comportamiento real.
  **No taggear un commit con `[skip ci]`** (el tag push también es push;
  taggear el merge commit del PR). **Tampoco dejar `[skip ci]` en commits de la
  rama**: el squash merge copia sus mensajes al cuerpo del commit de `main` y
  GitHub omite el run de `main` (PR #11, 2026-12-28; remedio:
  `gh workflow run build-android.yml --ref main`). El artifact de Actions
  caduca (~90 días): la referencia permanente del APK aceptado es el GitHub
  Release del tag, no el artifact.
- `gh` 2.45 no tiene `pr update-branch`: una rama detrás de main se rebasa a
  mano antes de push (WIP = 1); si no, CI doble (~13 min).
- **Smoke headless (`nsh test`) corre solo en tags** (`release-checks`):
  compila la app + el runner headless en el directorio target de Cargo (~7 min +
  ~6 min en frío en el runner de GitHub; `rust-cache` lo cachea, con
  `cache-on-failure` para no perder ~16 min si falla; medido en v0.1.0:
  `nsh test` 11m08s con caché vs 12m39s en frío). `App.test.tsx` se quedó
  con textos del spike viejo ("Arpía — entorno Linux") cuando la raíz pasó a la
  WelcomeView: al cambiar textos de `src/welcome.rs`, actualizarlo; el fallo
  solo aparece al taggear. `nsh update-manifest` exige `"updater"` en
  `nsh.json` (no existe aún) y archivos `<name>-<version>-<platform>.apk`: el
  release publica el APK + `.sha256`; el manifiesto queda para cuando haya
  updater.
- **Versión del APK**: `nsh package --app-version` y `--build` pisan
  `nsh.json` (`main.rs` opciones `app_version`/`build`; `package.rs:3013` y
  `android.rs:818` los aplican a versionName/versionCode). El workflow fija
  en ramas `versionName=<nsh.json version>-lab.<run_number>` y
  `versionCode=<run_number>`, y en tags `versionName=<tag>` (exige igualdad
  con `nsh.json version`) con `versionCode=<run_number>`. El run number es
  monótono (instala como update) y evita bumpear `nsh.json` en cada PR;
  `nsh.json build` queda para builds locales. `pre-pr.sh` ya no vigila build.
- **Caché de CI (diagnóstico 2026-12-27)**: `Swatinem/rust-cache@v2` con
  `workspaces: .nsh/rust -> target` en el job `build` era **inútil**: el step
  corre antes de que `nsh` cree `.nsh/rust` (log: `does not exist`; el cache
  guardado pesa ~1 KB). Se quitó del job `build`; queda solo en
  `release-checks` (tags). No se cachea el target de Cargo: su frescura es por
  mtime y un restore da hit/rebuild falso; `sccache` cachea por contenido.
- **sccache + perfil `runner`**: el perfil de NSH hereda release (LTO fat,
  1 CGU), y con LTO sccache no aprovecha el enlace Android: cada run volvía a
  compilar `libnsh.so` (~8 min v0.11.1). En previews (non-tag) el workflow
  exporta `CARGO_PROFILE_RUNNER_LTO=false` y
  `CARGO_PROFILE_RUNNER_CODEGEN_UNITS=16` (Cargo permite override de perfil
  por entorno; nsh ya usa `CARGO_PROFILE_RUNNER_STRIP`); los tags conservan
  el perfil release original. Clave de caché
  `sccache-v1-{lab|release}-<hash(Cargo.lock, patch)>`: separada por perfil y
  solo dependiente de deps, para que `main` siembre la caché por defecto que
  ven todas las ramas (las cachés de rama no se ven entre sí). Subir
  `SCCACHE_CACHE` invalida la época cuando cambie el perfil: `actions/cache`
  no re-guarda si la clave primaria ya existe. **Medido (2026-12-27)**: frío
  `52126646920` 10m50s (job 642s; sccache 0 hits/785 misses Rust; host 2m46s +
  `libnsh.so` 6m31s) → caliente `52128532126` 2m54s (job 174s; sccache
  935/942 = 100%, 0 misses; package 122s: host 31s + `libnsh.so` 1m13s + APK
  7s + restore 5s), repetido en `52129955684` 2m52s. El primer run de `main`
  tras el merge (`52130626244`, `b98900f`) fue frío como se esperaba: 11m52s
  (job 704s; host 2m47s + `libnsh.so` 7m40s; 0 hits / 785 misses Rust) y
  guardó 809 MB en `sccache-v1-lab-74f9f8b…` de `refs/heads/main`.
  **Restore cruzado verificado (2026-12-28)**: push a
  `chore/fix-skip-ci-comment` (`8d15da8`, run `52202525214`) 2m50s (job 163s;
  sccache 935/942 = 100%, 0 misses; restore 8s; package 102s).
- **Tamaño del APK de laboratorio (diagnóstico 2026-12-28)**: el artifact
  `arpia-apk-arm64-v8a` pesa ~11.57 MB frente a ~9.96 MB del tag `v0.1.0`
  (+1.62 MB, +16%). No es código, deps ni uProot (sin diff de app/deps/assets
  desde `v0.1.0`; uProot ya iba en `v0.1.0`): es el override lab
  (`CARGO_PROFILE_RUNNER_LTO=false`, `CODEGEN_UNITS=16`), que agranda
  `libnsh.so` al quitar el LTO fat/1 CGU. Los tags saltan ese paso y conservan
  el perfil runner original (LTO fat, 1 CGU, `strip=true`): el APK de release
  no engorda. Si una auditoría exige un APK representativo sin tag, compilar
  con perfil release (no es el artifact de preview).
- **Perfiles y features de compilación NSH (investigación 2026-12-28)**:
  `nsh.json` no tiene perfiles de Cargo; NSH genera su workspace raíz en
  `.nsh/rust` con perfiles fijos: `runner` (hereda release: `lto="fat"`,
  `codegen-units=1`, `strip=true`; lo usa `nsh package` para la lib Android),
  `describe` (opt-level 0, CGU 256, sin LTO/debug, para describir la app) y
  `dev` (app opt-level 0 + debug; deps opt-level 3 line-tables-only; lo usan
  `nsh run`/`nsh test`; `nsh run --target android` compila debug sin LTO). El
  `[profile.*]` de la app no aplica: NSH solo copia `[patch]`. `nsh package` no
  tiene flag de perfil Cargo (`--profile` es provisioning iOS/macOS); los
  knobs reales son env de Cargo (`CARGO_PROFILE_RUNNER_*`, `CARGO_BUILD_JOBS`,
  `RUSTC_WRAPPER`), que NSH hereda (por eso el preview usa `LTO=false`/`CGU=16`
  y el tag conserva `runner`). `nsh build --release` es minify/bytecode de TSX,
  no un perfil Cargo.
  **Features nativas (palanca sin usar)**: `nsh.json` `"features"` solo
  conserva features extra (no quita). En apps Rust, si la app no declara
  `nsh-platform-android`, NSH pone `RUST_APP_PLATFORM` completo (`shader`,
  `editor`, `emoji-picker`, `highlight`, `math`, `plot`, `rich-editor`, `term`,
  `websocket`, `updater`, `svg`); y `nsh-base` conserva sus defaults si la app
  no pide `default-features=false` (`editor`, `highlight`, `plot`,
  `rich-editor`, `term`). Arpía declara `nsh-base` con defaults ON y no declara
  `nsh-platform-android`, así que compila features que no usa (solo necesita
  `term` por `src/terminal.rs` y `svg` por los iconos inline). NSH documenta el
  recorte en `nsh/docs/dev/features.md`: declarar en `Cargo.toml`
  `nsh-base = { ..., default-features = false, features = ["term"] }` y, para
  Android, `nsh-platform-android = { ..., default-features = false, features =
  ["svg", "term"] }`; al aplicarlo actualizar `Cargo.lock` /
  `scripts/check-nsh-version.sh` y subir la época `SCCACHE_CACHE` si el lock no
  cambia. Pendiente medirlo en rama antes de adoptar.
- **No duplicar builds**: no hay trigger `pull_request`; el run `push` del HEAD
  emite el check requerido `build (arm64-v8a)` (protección de main: `strict`
  + ese contexto exacto) y el mismo artifact que se prueba en tablet. Un push
  nuevo a la rama cancela el run anterior; `main` no se cancela y usa su run
  para referencia/sembrar caché. Releases/tags en pausa hasta MVP.
- **UI adaptativa en NSH**: no hay media queries CSS; se lee
  `horizontal_size_class()` (reactive; < 600 pt = `Compact`, ≥ 600 =
  `Regular`) o `window().width`. Para no remontar paneles al rotar (el
  terminal spawnea sesión al montar), mantener los hijos montados y cambiar
  solo estilos (`style_when`/`style_with`); `flex_col_reverse` deja el primer
  hijo (el rail) al fondo en `Compact` sin reordenar el árbol.
- **Gauges/anillos en NSH**: el canvas dibuja arcos con `Painter`
  (`arc`, `line_cap(LineCap::Round)`, `stroke_style(CanvasGradient)`) y los
  números animados se pasan como `&AnimatedValue` (`arc(..., &end)`); el
  `AnimatedValue` lo mueve un `effect` con `timing` (`motion-base`). El canvas
  de NSH solo funciona en nativo (Android sí, web no). Para superponer texto
  al canvas: hijo `.absolute().inset_0()` (el absoluto es relativo al padre
  sin necesitar `relative()`).
- **Métricas del host que NSH no expone (investigación 2026-12-29)**: NSH
  0.11.1 no tiene API de CPU del host, térmica, batería ni cpufreq (solo el
  monitor de rendimiento propio `perf_stats()`). Alternativa para CPU del host:
  `engine/src/services/host_probe.rs` lee `/proc/stat` directo; si SELinux lo
  bloquea, usa `GuestStats.per_core_pct` del agente (que lee el `/proc/stat`
  virtualizado por uProot, sintetizado desde contadores del host). La topología
  big.LITTLE sale de `/sys/devices/system/cpu/cpu*/cpufreq/{cpuinfo,scaling}_max_freq`
  (se intenta una vez; si está denegada queda `Unknown`). Térmica/batería se
  leen directo de `/sys/class/thermal` y `/sys/class/power_supply` (best-effort;
  uProot no las virtualiza: sus `/sys/class/{thermal,power_supply}` solo tienen
  el directorio si hay passthrough). En Android real, si `/proc/stat` directo
  falla, la card muestra fuente `uProot` y una nota; no se inventan lecturas.
- **`sysinfo` 0.40.5 como sensor del panel (evaluado 2026-12-29, NO adoptado)**:
  oráculo `arpia-inspect host-sysinfo` tras feature `lab-sysinfo` (solo
  laboratorio; el APK no la enlaza). CPU: paridad exacta cuando `/proc/stat` se
  mueve (`19.6%` sysinfo vs `19.6%` host-cpu) pero devuelve `0.00` en ventanas
  sin delta y, si Android bloquea `/proc/stat`, cae a `/proc/cpuinfo` con 0%
  fijo y sin fallback al guest: no sustituye `HostCpuSampler`. Medido en este
  entorno: System 7.8 ms/RSS 0; Components 1.9 ms (0 ítems: `/sys/class`
  denegado, solo hwmon/thermal, sin batería); Networks 8.9/11.8 ms (0
  interfaces: solo `/sys/class/net`, sin fallback a `/proc/net/dev`); Disks
  1.26 s init / 1.05 s refresh (127 montajes; inviable en el loop, un `statvfs`
  puntual basta); Processes 399–403 ms y +1.5 MB RSS (incluye hilos duplicados;
  el feed del agente ya es mejor). En esta sesión `load_avg=0`/`uptime=0` por
  `/proc` particular y `cgroup=None`. No añadir `sysinfo` a `arpia-engine`/APK;
  usarlo solo como oráculo de comparación y copiar técnicas puntuales (p. ej.
  `__system_property_get` directo para props Android).
