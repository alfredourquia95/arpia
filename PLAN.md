# Plan de Desarrollo e Ingeniería — Arpía

> Normativo. Complementa a `proyecto-arpia.txt` (fuente de verdad de arquitectura y fases)
> con las prácticas de ingeniería exigidas por las guías de nsh.dev (Coding Guides,
> modo Rust y Testing) y la referencia operativa de `qrush-ide`
> (clonado en `/workspace/qrush-ide`).
> Fecha: 2026-12-16.

---

## 1. Modo de la app (decisión fija)

Arpía es una **app NSH 100 % Rust** (`nsh.json`: `"rust": "."`, `"root": "App"`).
Consecuencias que manda nsh.dev:

- No hay QuickJS ni TSX en runtime; todo el dominio en Rust.
- `cargo check --all-targets` y `cargo test` cubren la UI real.
- Ediciones Rust bajo `nsh run` = rebuild + restart (no hay hot update).
- Las deps `nsh-*` se mantienen **siempre** en la versión del `nsh` instalado (0.10.1);
  un mismatch es un problema de build, no algo que rodear con un pin.
- Se conserva `App.test.tsx` (`open(".")`) solo para correr flujos en plataforma real
  con `nsh test --target android`.

## 2. Regla maestra y su traducción a las 3 crates

> **Un componente corre una vez; solo se re-ejecutan los bindings que leen la señal que cambió.**

| Capa | Dueño de estado | Prohibido |
|---|---|---|
| `arpia-core` (dominio puro, zero deps) | Ninguno (es datos + traits) | Depender de NSH, tokio o IO |
| `arpia-engine` (tokio) | Estado de servicios en su propio runtime | Importar NSH; tocar señales |
| `arpia` (UI NSH) | Señales NSH (store `Copy` de signals) | Lógica de negocio en el cuerpo de un componente |

Flujo de datos (obligado): `acción → ActionRegistry → Servicio → DomainEvent en StateStore
→ bridge NSH → señal reactiva → binding`. La UI **nunca** llama servicios directamente.

### Reglas nsh.dev aplicadas al código Rust de UI

- **Bindings, no snapshots**: un valor que cambia viaja en una closure
  (`text(move || format!(...))`), jamás leído en el cuerpo del componente.
- **`SharedString`** para todo texto de UI retenido (props, señales, títulos); `String`
  solo para buffers en edición; `&str` para lectura puntual.
- **Controlled by default**: el valor entra como prop, el componente emite el cambio
  pedido (`cx.emit`), el dueño escribe. Prohibido `signal(props.x.get())`.
- **Señales no son `Send`**: el engine (tokio) calcula y devuelve valores; el bridge
  escribe las señales. El patrón ya resuelto en qrush-ide (`qrush-bridge`: canal
  bounded + drenador en el thread del engine) es la plantilla para `arpia/src/bridge.rs`.
- **Un dueño por estado**: store de app = struct `Copy` de signals creado en el root,
  sus métodos son los únicos escritores; `use_context` solo en el cuerpo (nunca en
  listeners/timers); estado de vista transitorio = signal del componente que lo renderiza.
- **Identidad estable**: claves de dominio (`node.id`), nunca índices; test ids con
  namespace (`delete-${id}`).
- **Listas**: `list` virtualizado por defecto para colecciones que crecen (Explorer,
  log del agente, historial); estado por ítem en datos con id, nunca signals creados
  en la fila (las celdas se reutilizan).
- **Async**: trabajo largo con `blocking`/`background` y resultado escrito en `spawn`;
  datos derivados de una señal con `resource` (descarta resultados vieos solo);
  tareas de un press con handle retenido y cancelación.
- **Decisiones inmediatas son props** (`disabled`, `close_on_escape`), nunca callbacks
  que devuelvan booleanos.
- **Colores solo por tokens**: `theme().primary` / `theme().color("up")`; prohibido hex,
  `rgb()`, clases de paleta. Tokens custom en `theme.json` (`cssVars`), envueltos en
  funciones del módulo `ui/theme` con fallback visible en review.

## 3. Cimientos de UI antes que las pantallas (Fase 1 lo exige)

Orden obligatorio de nsh.dev, aplicado antes de la primera pantalla:

1. **Targets explícitos**: Android (primario, touch, 48 dp, back handler, safe areas)
   y desktop Linux (dev, teclado, `mod+` shortcuts). Compartir semántica, adaptar
   densidad/navegación (`when(desktop, ..)` en el shell).
2. **`theme.json`** con roles semánticos light/dark (fondo, foreground, card, primary,
   destructive, border, ring + tokens propios: `git-modified`, `git-added`, `git-deleted`,
   `pr-open`, `pr-merged`, `check-fail` — inspirados en el `theme.json` de qrush-ide)
   y tokens de motion (duraciones 150–200 ms, easings, distancias).
3. **Capa `src/ui/`** con el set básico de controles estilizados (Button, Card, Input,
   Tree row, Badge, StatusBar, Icon SVG de UNA familia). Los controles aceptan
   `variant`, `size`, estados y slots — nunca colores ni radios. Las pantallas componen
   solo desde esta capa; un look que falte se añade como variante aquí primero.
4. **`DESIGN.md`** con el motion inventory de cada pantalla (escrito antes de su código,
   verificado en la app corriendo antes de darla por hecha) y el checklist final de
   diseño (radio, tipografía, spacing, alineación, color, hover, pressed, estados,
   motion) ejecutado en screenshots light/dark.
5. **Accesibilidad y teclado son requisito**, no pulido: todo accionable funciona por
   teclado con foco visible (`focus_visible`), roles y nombres para screen reader,
   overlays que cierran con Escape/back desde el de arriba.
6. **Iconos SVG** a través del `Icon` de `ui/`; prohibidos caracteres de texto o emoji
   como iconos en GUI.

## 4. Estructura de repositorio objetivo (Fase 0)

```text
arpia/
├── nsh.json                  # "rust": "src", "root": "App"  (crate de UI en src/)
├── Cargo.toml                # [workspace] members: core/, engine/, src/
├── core/   (arpia-core)      # model/ events/ ports/ state/ — zero deps
├── engine/ (arpia-engine)    # services/ infra/ actions.rs capabilities.rs — SIN NSH
├── src/    (nsh-app-arpia)   # UI NSH: lib.rs, bridge.rs, ui/, screens/
├── tests/                    # contract tests del engine; e2e opt-in
├── scripts/validate-fast.sh  # gate pre-push (plantilla de qrush-ide)
└── .github/workflows/build-android.yml  # CI de qrush-ide adaptado
```

Dependencias hacia adentro: `src → engine → core ← (adapters)`. Verificado en build:
`cargo check` de `arpia-core` y `arpia-engine` no puede ver NSH (regla de dependencias
del workspace, con comentario en el Cargo.toml raíz como hace qrush-ide).

## 5. Estrategia de pruebas (pirámide nsh.dev + insta)

| Nivel | Herramienta | Comando | Cubre |
|---|---|---|---|
| Unit dominio | cargo test | `cargo test -p arpia-core` | Transiciones, parsing, orden; <100 ms |
| Snapshots | insta | `cargo insta test` | Estabilidad de la serialización de `DomainEvent` (aditivo, versionado) |
| Contract puertos | fakes vs adaptadores | `cargo test -p arpia-engine` | Cada trait (`FsPort`, `GitPort`, `ScaffoldPort`...) tiene suite de contrato que pasa **tanto con el fake como con el adaptador real** |
| CLI vivo | arpia-dev | `cargo run --bin arpia-dev -- ...` | Servicios reales con salida legible, `events tail` |
| UI headless | `nsh_testing::Headless` | `cargo test -p arpia` | Bridge DomainEvent→señales, vistas reaccionan; `EngineConfig` con `StubNetwork`, `MemoryStorage`, `Clock::manual` |
| Plataforma | `nsh test --target android` | `*.test.tsx` + screenshots | Lo que el headless no prueba: input nativo, apariencia, IME, gestures |

Reglas de testing de nsh.dev que se adoptan literalmente:

- Se prueba **lo que el usuario ve** (textos, roles, labels); prohibido exportar
  señales para que un test las lea.
- Cada feature cubre: flujo principal end-to-end, **cada estado alcanzable**
  (empty/loading/error/poblado), resultados viejos (stub con `delay` + segunda
  petición), persistencia (`MemoryStorage`), back (`app.back()` + estado de la página
  de abajo), reciclaje de `list` (scroll largo + aserción de datos correctos), y cada
  botón de cada diálogo vía `on_dialog`.
- Red de git: bug reproducible deterministicamente ⇒ test de regresión primero.
- Selectores como usuario: `role:button[Save]`, `label:...`, `test_id` solo para lo
  repetido o traducido.
- `nsh test nsh.json --trace` antes de añadir cualquier caché; rendimiento se mide,
  no se asume.

## 6. Gate de validación (por cambio y pre-push)

Plantilla de qrush-ide (`scripts/validate-fast.sh`), adaptada:

```bash
# rápido, por cambio (segundos):
cargo check --workspace --all-targets
cargo test -p arpia-core -p arpia-engine   # legos del dominio

# pre-push (obligatorio):
bash scripts/validate-fast.sh              # + tests UI headless
cargo clippy --workspace --all-targets -- -D warnings   # sin allows amplios
cargo fmt --check
cargo insta test                                    # snapshots

# pesado, con criterio:
nsh check && nsh test                  # todo headless
nsh test --target android              # plataforma real (dispositivo/emulador)
cargo test -p arpia --features e2e     # opt-in: uProot + Ubuntu Base real
```

CI (`.github/workflows/build-android.yml`, plantilla de qrush-ide): un solo job
que compila y empaqueta el APK arm64 firmado (tablet/sideload); en tags `v*`
publica release con APK + `latest.json` para el updater. Secrets de firma
`KEYSTORE_BASE64`, `KEYSTORE_PASS`, `KEY_ALIAS` **configurados el 2026-12-20**
(keystore `arpia-release.jks`, alias `arpia`, fuera del repo en
`/root/arpia-signing` — respaldar offline). Application id desde el 2026-12-20:
**`com.alfredourquia95.arpia`** (nsh.json, `work_dir()` del engine y `app_id`
del bin desktop). El **AAB para Play se implementó y verificó el 2026-12-20
(commit `54e2d1b`) pero se quitó a pedido del usuario** hasta que lo necesite;
el flujo (package `--format aab` + inyección en `base/lib/<abi>/` + re-firma
con `jarsigner` — el AAB sale con JAR signing, apksigner no firma AABs — +
`bundletool validate`) quedó documentado en el historial de ese commit y en
TRABAJO.md. Para cada subida a Play hay que subir `build` (versionCode) en
`nsh.json`. Sin job de validación: la validación es local con el gate de arriba.

## 7. Referencia qrush-ide — qué se copia y qué no

| De qrush-ide | Hacia Arpía |
|---|---|
| `qrush-infra-container` (`UprootContainer`: binario embebido `include_bytes!`, `bootstrap_blocking`, `exec_blocking`, `libuproot.so` en `nativeLibraryDir`) | `arpia-engine/src/infra/uproot.rs` — mismo patrón, rootfs **Ubuntu Base 24.04.5** en vez de Alpine |
| `qrush-infra-distro` (`ensure_ubuntu_rootfs`, `UbuntuArch::current()`, tar+flate2) | Adaptador de distro de Arpía |
| `qrush-bridge` (canal bounded tokio + drenador en thread del engine, lifecycle al cerrar componente) | `arpia/src/bridge.rs` |
| `theme.json` con tokens git/PR, fuente JetBrains Mono embebida | `theme.json` y assets de Arpía |
| `scripts/validate-fast.sh` y CI de APK firmado | `scripts/` y `.github/workflows/` |
| Regla de dependencias comentada en el Cargo.toml raíz | Igual, con `core ← engine ← src` |
| **No copiar**: los 21 crates (Arpía empieza con 3), feature crates de IDE (editor/LSP/terminal), QuickJS | — |

## 8. Orden de ejecución por fases (criterios de salida)

- **Fase 0 — Fundación**: workspace 3 crates; `DomainEvent { WorkspaceOpened,
  ProjectCreated, Error }` con snapshots insta; `ProjectScaffoldPort` + `FakeScaffoldPort`
  + `UprootScaffoldPort` (suite de contrato); binario `arpia-dev project new`.
  *Sale cuando*: gate pre-push verde y `arpia-dev project new --template rust mi-app`
  crea la estructura esperada.
- **Fase 1 — Workspace Start**: primero los cimientos de UI (§3: theme, `src/ui/`,
  DESIGN.md), luego `WorkspaceStartView` (3 tarjetas) + bridge. *Sale cuando*: test
  headless monta la vista, tap en "Rust" emite `ProjectCreateRequest`, y el proyecto
  aparece en el ExplorerService.
- **Fase 2 — Explorer**: `FsPort`/`GitPort` (gix lectura, git CLI en uProot escritura),
  árbol con `list` virtualizado + overlays, `ActionRegistry`, señal `selection`.
  *Sale cuando*: criterio de éxito del MVP (§5 del documento maestro) se cumple sin
  tocar terminal.
- **Fases 3–7**: siguen el documento maestro; cada fase añade su contrato de puertos,
  sus snapshots de eventos y sus tests headless antes de considerarse hecha.

## 9. Reglas para agentes de IA (de nsh.dev, obligatorias aquí)

Antes de editar: leer la implementación más cercana, sus tests, los exports del módulo
y la referencia de nsh.dev del elemento a usar. **Nunca inventar una API**: el nombre
se verifica en la fuente del crate resuelto (`cargo metadata` da la ruta) o en
`.nsh/types`; nada de escribir por analogía con React/RN/CSS.

Por cada cambio, el agente puede nombrar:

1. dueño del comportamiento y dueño de la presentación;
2. identidad retenida y ciclo de vida del estado;
3. contrato de press/teclado/foco/accesibilidad;
4. dueño de layout y scroll;
5. tokens de tema y excepciones intencionales;
6. el test que fallaría si el comportamiento regresara.

Checklist final antes de abrir un cambio (implementación de nsh.dev): ownership
explícito; funciones plain vs componentes elegidas a propósito; claves estables;
tokens en vez de literales; press/teclado/foco/disabled/overlays juntos; decisiones
inmediatas como props; rutas loading/empty/error/cancelación representadas; datasets
largos en `list`; API pública solo ensancha; tests en la capa adecuada (headless y
plataforma); `fmt` + clippy + `nsh check` + tests passam.

---

## 10. Plan de ejecución — Fase 1 (ajuste 2026-12-17)

Descomposición operativa de la Fase 1 (§8) con criterio de salida por paso.
Cada paso se considera hecho solo cuando su **chequeo** pasa; el avance se
registra aquí con fecha.

### Ajustes de alcance (decididos 2026-12-17)

- **A1. Verificación del Explorer se mueve a Fase 2.** El doc maestro (Fase 1,
  pruebas) pide "los archivos aparecen en el ExplorerService", pero
  ExplorerService/FileWatcher son entregables de Fase 2. En Fase 1 la creación
  se verifica hasta: `ProjectCreated` cruza el bridge y se ve en una señal
  (feedback en UI). La integración con Explorer se prueba en Fase 2.
- **A2. Deep link `arpia://workspace/new` queda condicional.** Antes de
  comprometerlo se verifica soporte real de deep links en NSH 0.9 (docs/código
  del crate resuelto). Si no existe en 0.9, se elimina del alcance de Fase 1
  (queda para cuando la plataforma lo soporte) — nunca se inventa la API.
- **A3. El flujo de creación usa `FakeScaffoldPort` en tests headless.**
  `UprootScaffoldPort` real sigue sin probar (requiere entorno uProot); la
  Fase 1 no lo bloquea. El binario real puede elegir adaptador por flag.

### Pasos

**P1-U — Entorno real: uProot + Ubuntu on-demand (prioridad 2026-12-17, antes que las pantallas)**

Decisión: **sin Alpine embebido**. Solo Ubuntu Base 24.04.5 descargado under-demand
(URLs y SHA-256 publicados, mismo patrón que `qrush-infra-distro`). El binario
`uproot` (590 KB, estático) sí se embebe como asset del engine.

- [x] P1-U.1 Portar `ensure_ubuntu_rootfs` a `engine/src/infra/`: descarga con
  progreso, verificación SHA-256, extracción con hardlinks, marker de listo.
  *Chequeo local:* el download+hash+extract ya está probado a mano (spike
  2026-12-17: tarball OK, hash `a91d5a...` verificado, rootfs extraído); el
  porta se prueba con la suite de qrush (`tests/ubuntu_amd64.rs` como plantilla)
  + `--fake`/temp dir.
- [x] P1-U.2 `UprootExecPort` en engine (patrón qrush-infra-container): argv
  `uproot -r <rootfs> -0 -- <cmd>`, binario uproot embebido (`include_bytes!`,
  asset `engine/assets/uproot-aarch64`), sin NSH.
  *Chequeo local:* contrato del ExecPort con stub (la suite de Fase 0 ya cubre
  la composición); la exec real vive en el gate e2e opt-in.
- [x] P1-U.3 `UprootScaffoldPort` real sobre `UprootExecPort`: dentro del guest
  se necesita el binario `nsh` (asset release `nsh-gpui-linux-arm64.tar.gz`
  v0.9.0 + su `.sha256`, descargado al work dir o bind-mount con `-b`).
  *Chequeo:* la suite de contrato corre contra el adaptador real **en dispositivo**;
  local corre contra fake (A3).
- [x] P1-U.4 **Spike en tablet — CERRADO con evidencia en dispositivo real (2026-12-17):**
  pantalla "entorno" en la app (`src/spike.rs`: botones *Preparar entorno* / *Probar
  contenedor*, log en vivo, `libuproot.so` inyectado por CI en `lib/arm64-v8a/`).
  - ✅ Preparación on-demand completa: Ubuntu Base 24.04.5 (29.936.675 B) + CLI nsh
    v0.9.0 (85.384.126 B) descargados, SHA-256 verificados y extraídos en
    `/data/data/com.example.arpia/arpia-env`.
  - ✅ **glibc dentro de uProot en dispositivo real: `✓ guest glibc: PRETTY_NAME="Ubuntu 24.04.5 LTS"`**.
  - ✅ Diagnóstico del guest: `proc=117 entradas` (uProot virtualiza /proc), bind
    `projects/` visible, `env` completo (`HOME=/root`, PATH, SHELL), `cwd=/` confirmado.
  - ✅ **`nsh init spike-app --template rust` real dentro del guest** — contrato
    probado en dispositivo: **DIR relativo + `--workdir=<projects>`** (uProot no
    hereda el cwd del host; el hijo arranca en `/` — reproducido local con rootfs
    musl). Un DIR **absoluto** falla en dispositivo con `error No such file or
    directory (os error 2)` sin ruta (2 runs; causa raíz no aislada, irrelevante:
    el contrato relativo funciona). Contrato del engine revertido a la forma
    probada, rojo→verde en `contract_scaffold.rs`.
  - `✓✓ entorno confirmado: Ubuntu + nsh viven dentro de uProot` — **Fase 1 (UI) desbloqueada.**

**Resultado del spike local (2026-12-17) — qué se puede y qué no:**

| Prueba | Local (sandbox jcode) | Tablet real |
|---|---|---|
| uProot 0.3.2 arranca guests | ✅ (`echo`, musl, bind mounts `-b`) | ✅ (qrush lo demostró) |
| Ubuntu Base 24.04.5 download+SHA256+extract | ✅ verificado a mano | ✅ (qrush `ensure_ubuntu_rootfs`) |
| Binarios **musl** dentro del rootfs Ubuntu | ✅ (`MUSL_IN_UBUNTU_OK`) | — |
| Binarios **glibc** dentro de uProot (`/bin/sh` Ubuntu, `nsh`) | ❌ `libc.so.6: failed to map segment` — el sandbox de dev **ya es proot anidado** (jcode, seccomp ×2, `NoNewPrivs`); el mmap `PROT_EXEC` del guest lo bloquea el host, no uProot | ✅qrush corrió `/bin/sh` de Ubuntu en la tablet (confirmado por el usuario) |
| `nsh init` dentro del guest | ❌ mismo muro (el CLI `nsh` es glibc dinámico: `/lib/ld-linux-aarch64.so.1` + `libgcc_s.so.1`) | ⚠️ pendiente del spike P1-U.4 |
| Cadena completa CLI `--uproot` hasta el exec del guest | ✅ verificada local (probe 2026-12-17: toolchain descargado+verificado, bind mounts, uProot lanza y el guest intenta cargar `nsh`; sólo falla el mmap de glibc del sandbox) | ⚠️ P1-U.4 |

Conclusión: todo el código del engine (P1-U.1 a P1-U.3) se escribe y se prueba
local contra stubs/fakes; la única afirmación que exige la tablet es "glibc +
`nsh init` corren dentro de uProot en dispositivo", y la evidencia de qrush-ide
hace casi seguro que sí.

**P1-T — Terminal multisesión (decisión del usuario 2026-12-18: antes que P1.0)**

Primera pieza de Fase 1 por decisión explícita del usuario: un terminal
**multisesión**, independiente, en su propio componente visual, con el
elemento `Terminal` de `nsh/base` (verificado en la fuente del crate resuelto
0.9.0: `src/term/mod.rs`, feature `term` por defecto). El componente NO
arranca programas: la app le conecta una fuente de bytes (`write_bytes` /
`on_data` / `on_resize`), igual que el ejemplo de nsh.dev.

Arquitectura (regla de dependencias intacta: engine sin NSH):

- **core**: puerto `PtyPort` + `PtySession` (spawn, write_input, resize,
  is_alive, kill) — el contrato que todo adaptador cumple.
- **engine**:
  - `infra::pty::NativePtyPort` — PTY del host vía `portable-pty` (desktops;
    `UnixPtySystem` / ConPTY). En Android devuelve `Unsupported` hasta que el
    adaptador uProot-PTY se pruebe en dispositivo (mismo patrón que el spike).
  - `infra::fake::FakePtyPort` — referencia de contrato: salida determinista
    con ANSI de colores + eco de la entrada (así los headless ven "sintaxis de
    colores" sin shell real).
  - `services::terminal::TerminalService` — N sesiones vivas; buffer de
    salida versionado por sesión (patrón producer/drainer de `SpikeLog`),
    tope por sesión, `poll(id, version)` para el drainer de la UI.
- **UI (`src/`)**: `TerminalPanel` — componente visual independiente:
  barra de pestañas (una por sesión + botón nueva), `Terminal` de la sesión
  activa con `component_ref`, drainer que proyecta bytes→`write_bytes`,
  `on_data`→`service.write`, `on_resize`→`service.resize`. Colores solo por
  tokens de tema; sin hex.

Pasos:

- [x] P1-T.1 Puerto `PtyPort`/`PtySession` en core + `FakePtyPort` en engine.
  *Chequeo:* `cargo check --workspace` contra el contrato del fake (sin tests,
  regla de solo checks del 2026-12-18).
- [x] P1-T.2 `NativePtyPort` (portable-pty) con `Unsupported` en Android.
  *Chequeo:* `cargo check --workspace` en desktop; en Android el adaptador
  devuelve `Unsupported` explícito.
- [x] P1-T.3 `TerminalService` multisesión (spawn/close/write/resize/poll).
  *Chequeo:* `cargo check --workspace` (el servicio compila contra el fake;
  dos sesiones independientes se verifican visualmente en desktop).
- [x] P1-T.4 `TerminalPanel` en la UI + `cargo check --workspace` verde.
  *Chequeo:* solo checks (regla del 2026-12-18); verificación visual en
  desktop con shell real, y en Android hasta P1-T.5.
- [x] P1-T.5 (dispositivo) adaptador uProot-PTY: shell del guest con PTY sobre
  `uproot`. *Implementado 2026-12-18:* `infra::pty::uproot::UprootPtyPort` —
  PTY Unix98 manual (`posix_openpt`+`grantpt`+`unlockpt`+`TIOCGPTN`; bionic no
  exporta `openpty`) + `setsid`/`TIOCSCTTY` en `pre_exec`; sesión por defecto
  `/bin/bash -i` del guest. *Chequeo:* `cargo check` host y
  `--target aarch64-linux-android` verdes; **evidencia en tablet 2026-12-19
  (confirmada por el usuario):** sesión viva sobre el guest, flujo normal
  (probar contenedor → crear sesión de terminal).
- [x] P1-T.6 sesión arranca en `projects/` + diagnóstico de binds en modo PTY.
  *Evidencia en tablet 2026-12-19:* los binds `-b` NO aparecen dentro de la
  sesión interactiva (`ls /data` → ENOENT), aunque sí funcionaron en modo exec
  (probe P1-U.4 listó `projects/`). qrush nunca probó `-b` en tablet; la
  diferencia con el probe es `--workdir=<projects>` + cwd del host.
  *Cambio:* `UprootPtyPort` arranca las sesiones sin cwd explícito en
  `<work>/projects` vía `--workdir` (forma probada en P1-U.4) y crea el dir si
  falta. *Diagnóstico:* uProot resuelve `--workdir` a través del jail — si la
  sesión abre dentro de `projects/`, los binds están activos; si abre en `/`,
  el choral de binds en modo PTY sigue roto (root cause pendiente).
  *Chequeo:* fmt + clippy + check verdes en host y `aarch64-linux-android`;
  **evidencia en tablet 2026-12-19 (APK de CI):** la sesión abre directo en
  `projects/` y los **binds están activos** (`cd ..` + `ls` muestra `projects`
  y `ubuntu`). El `--workdir` era la pieza faltante en modo PTY; la causa
  raíz interna en uProot 0.3.2 queda sin aislar pero el comportamiento es
  correcto. Pendiente aparte (tableta): `Preparar entorno` falla descargando
  el toolchain nsh a mitad de stream (github, 85 MB); ver TRABAJO.md.
- [x] P1-T.7 DNS del guest: `/etc/resolv.conf` real y legible. *Evidencia en
  tablet
  2026-12-19:* `apt update` dentro del guest falla con "Temporary failure
  resolving 'ports.ubuntu.com'". Ubuntu Base trae `/etc/resolv.conf` como
  symlink colgante a systemd-resolved (no corre bajo uProot) y el fallback
  interno de uProot (generar uno con 8.8.8.8/1.1.1.1 y montarlo) no se
  materializa en modo PTY. *Cambio:* `ensure_guest_resolv_conf` en
  `infra/distro.rs` escribe un archivo real en el rootfs (siempre visible por
  el bind; idempotente: no toca uno que ya tenga nameservers), llamado desde
  `ensure_ubuntu_rootfs` (rápido y post-extracción) y desde
  `UprootPtyPort::spawn` (así una instalación anterior al fix sana en la
  siguiente sesión sin re-preparar). *Segundo hallazgo (tablet 2026-12-20):*
  con el archivo ya escrito, `apt` seguía fallando igual — el modo heredaba el
  umask de la app (0600) y el método http de apt corre sandbox como usuario
  `_apt`, que no puede leerlo (`getent` como root sí resolvía; la red del
  guest estaba probada: TCP 443/53 OK). `ensure_guest_resolv_conf` ahora
  normaliza el modo a **0644** en cada llamada. *Evidencia de cierre:* tras
  `chmod 644 /etc/resolv.conf`, `apt update` descargó 39.1 MB en 9 s
  (4500 kB/s) — red del guest operativa de punta a punta.
- [x] P1-T.8 `nsh` por nombre dentro del guest: el prepare crea el symlink
  `<rootfs>/usr/local/bin/nsh` → `<work>/nsh/bin/nsh` (`ensure_guest_nsh_link`
  en `services/env.rs`; `/usr/local/bin` está en el PATH de todo shell y los
  binds 1:1 resuelven la ruta absoluta dentro del guest — el mismo truco del
  probe con `nsh init`). Antes el CLI solo era alcanzable con la ruta completa.
  Idempotente (se recrea en cada prepare); unix-only (no-op en Windows).
  *Evidencia en tablet 2026-12-20:* `nsh --version` → `nsh 0.10.1 (b799cb0)`
  en sesión (tras el re-prepare que disparó el upgrade de versión por marker),
  y el probe pasó con `✓✓ entorno confirmado`.
- [x] P1-T.9 run de arranque automático: `App()` dispara `prepare` una vez al
  construirse (`Once` + `spike::spawn_prepare`). Es idempotente: con entorno
  listo solo hace stats de markers/symlink y reporta (~4 líneas, sin red); en
  instalación fresca hace el bootstrap completo con progreso 5%. El botón
  "Preparar entorno" comparte la misma compuerta (`AtomicBool` in-flight):
  una corrida manual durante el arranque (o viceversa) reporta "ya en curso"
  en vez de pelearse por el work dir. El probe SIGUE manual a propósito —
  recrea `spike-app` en cada corrida (lo borra y regenera) y no debe correr
  en cada arranque.
  *Chequeo:* fmt + clippy + check verdes en host y check Android de libs
  (convención TRABAJO.md); **evidencia en tablet 2026-12-20 (APK de CI, run
  50577757871):** al abrir la app sin pulsar nada el prepare corre solo y
  termina — usuario confirma "excelente funcionó". Con esto cierran todas
  las tareas T de Fase 1 (P1-T.5…T.9); sigue P1.0 (cimientos de UI).

**P1.0 — Cimientos de UI (§3, obligatorios antes que cualquier pantalla)**

- [x] P1.0.1 `theme.json`: roles semánticos light/dark (background, foreground,
  card, primary, destructive, border, ring…) + tokens propios git/PR + tokens de
  motion (150–200 ms, easings, distancias). Inspirado en el theme.json de
  qrush-ide, paleta propia.
  *Chequeo:* `nsh check` verde; `grep` sin hex en código de presentación;
  captura light/dark de un scratch montando `theme()`.
  → HECHO 2026-12-20: `theme.json` con la paleta qrush-ide ("QRUSH Midnight")
  + tokens git/PR/motion; `nsh check` verde; validado con el parser real en
  `/tmp/theme-check` (cero claves ignoradas). La captura light/dark queda
  diferida (esta VM sin DISPLAY): tablet o máquina con pantalla.
- [x] P1.0.2 Capa `src/ui/`: controles estilizados que envuelven su
  contraparte `nsh/base` — mínimo para Fase 1: `Button`, `Card`, `Input`,
  `Badge`, `Icon` (una sola familia SVG). Aceptan `variant`/`size`/estados/slots;
  nunca colores ni radios en llamadas.
  *Chequeo:* test headless monta cada control y ejerce sus estados
  (pressed/disabled/focus); `cargo clippy -D warnings` verde.
  → HECHO 2026-12-20: `src/ui/` con Button (4 variantes × 4 tamaños, press
  0.97 + asentado suave + reduced motion, focus ring y disabled únicos),
  Card, Input, Badge (5 tonos) e Icon (Lucide v1.94.0, `currentColor`).
  Chequeo ajustado a la regla del proyecto (sin tests): scratch
  `/tmp/ui-check` consume la superficie pública desde afuera y construye los
  5 controles en todas sus variantes (compila y enlaza; la construcción en
  runtime pide el engine, como a todo componente NSH) + gate
  `validate-fast.sh` verde (clippy `-D warnings` incluido). Detalle y
  decisiones en TRABAJO.md.
- [x] P1.0.3 `DESIGN.md`: motion inventory de `WelcomeView` y `MainPanel`
  (escrito ANTES de su código) + checklist de acabado.
  *Chequeo:* revisión del inventario contra las guías de diseño de nsh.dev.
  → HECHO 2026-12-20: `DESIGN.md` con tokens de motion (theme.json extendido
  con `motion-instant/slow/stagger/distance-lg`, validados con el parser real
  de nsh-base), inventarios de ambas pantallas en el formato de las guías
  (9 clases de cambio, herramienta+tokens, reduced motion por fila) y
  checklist de acabado adaptado a tablet/Rust. Verificación en la app
  diferida a P1.2 (documentado en DESIGN.md §6).

**P1.1 — Estado y bridge (la columna vertebral reactiva)** — HECHO 2026-12-20

- [x] P1.1.1 `AppStore` en la raíz: struct `Copy` de señales, único escritor
  por método; `use_context` solo en cuerpos.
  *Chequeo:* test headless: mutación vía store se refleja en binding.
  → `src/store.rs`: `AppStore { env: Signal<EnvState>, status:
  Signal<SharedString> }` `Copy`; readers (`env()`/`status()`) para
  bindings, writers (`set_env`/`push_line`) los llama solo el bridge.
  `App()` lo crea y `provide_context`s. Chequeo headless diferido a P1.2
  (la mutación-vía-store-se-refleja-se-verifica-consumiendo el store en
  WelcomeView/MainPanel; regla "sin tests" del usuario).
- [x] P1.1.2 `src/bridge.rs`: canal bounded + drenador (patrón
  qrush-bridge), lifecycle al cerrar componente; el engine devuelve valores,
  el bridge escribe señales.
  *Chequeo:* test headless con `EngineConfig` stub: inyectar `DomainEvent`
  → la señal correspondiente cambia → binding lo renderiza.
  → `src/bridge.rs`: `sync_channel(256)` de std (tokio no cabe en el `Fn`
  de `set_interval`; `Receiver::try_recv(&self)` sí), `BridgeEvent::{Env,
  Line}`, sender por-engine en `RwLock` (lección qrush: un `OnceLock`
  global dejaría publicar al primero para siempre). `start()` spawna el
  drainer `set_interval(150 ms)` dueño del componente raíz → al cerrarse
  la app se cierra. Coalescea a lo último de cada tick (1 escritura de
  señal como máximo). `engine/src/services/env.rs`: `EnvState` +
  `PreparePhase` y `prepare_structured(report, state)` (commit `37ac06e`);
  `spike.rs` emite `BridgeEvent` (elimina `SpikeLog`). Gate
  `validate-fast.sh` verde; commits `37ac06e` + `7c2bbce`.

**P1.2 — Pantalla de bienvenida y panel principal** — HECHO 2026-12-20
(redefinido con el usuario; reemplaza al antiguo WorkspaceStartView de
tarjetas de plantilla)

Definición acordada (decisiones del usuario 2026-12-20):

1. **"Iniciar" espera el entorno:** el botón de la bienvenida muestra el
   progreso del boot-run (preparando X% / listo / error con reintento) y solo
   navega al panel cuando el entorno está preparado. El estado estructurado lo
   publica el prepare (hoy son líneas de log; hace falta una señal de estado —
   encaja con P1.1 AppStore/bridge).
2. **Bienvenida en cada arranque** (es la landing de la app; el boot-run ya
   corre en segundo plano mientras se ve).
3. **Panel principal con rail izquierdo** — archetype "sidebar workspace" de
   las Design Guides (navegación estable + área de trabajo `flex-1`).
4. **Rail v1 con solo dos secciones reales:** Terminal y Procesos. Los
   agregados (Proyectos, Git, Agente) entran cuando estén implementados.

- [x] P1.2.1 `WelcomeView`: identidad de Arpía (nombre + marca + bajada), 2-3
  propuestas de valor y botón **"Iniciar"** gateado por el estado del entorno
  (preparando con progreso / listo / error + reintento). Navegación
  bienvenida ↔ panel por señal dentro de una sola ventana (v1; `NavStack` con
  back del sistema queda como evolución). Se muestra en cada arranque.
  *Chequeo:* test headless: con entorno "listo" el tap navega; con
  "preparando" el botón muestra progreso y no navega.
  → `src/welcome.rs` + enum `Screen` en `lib.rs` (señal en la raíz, un
  solo dueño; las vistas la reciben como argumento). Las tres ramas del
  botón (Iniciar/Preparando…/Reintentar) leen la misma señal `EnvState`;
  Reintentar re-corre el boot-run. El chequeo headless queda sustituido
  por la regla "sin tests" del usuario: las vistas consumen el store de
  verdad (compilan y cablean) y la verificación runtime es en tablet.
- [x] P1.2.2 `MainPanel`: rail izquierdo (Terminal, Procesos) + área de
  trabajo `flex-1`; la tira de estado/acciones del entorno (Preparar/Probar +
  status) vive aquí (tira superior delgada o pie del rail — decidir al
  implementar, sin perder lo probado en P1-T).
  *Chequeo:* test headless: selección de sección cambia el área visible.
  → `src/panel.rs`: la tira eligió **arriba** (delgada): dot compartido +
  última línea de status + Preparar/Probar (`ui::button` Secondary/Sm) +
  barra del prepare debajo mientras corre. Rail con items `Row` (48 pt)
  y `selected` enlazado a la señal (acento de fondo). Las dos secciones
  quedan montadas y la inactiva `hidden()` (display:none — patrón de
  tabs de las guías): las sesiones del terminal sobreviven el switch
  (`terminal_panel` spawnea al montar).
- [x] P1.2.3 Sección **Terminal**: el hub multi-sesión existente (`terminal.rs`,
  P1-T) muda tal cual al panel; sesiones y binds intactos.
  *Chequeo:* evidencia en tablet: sesión abre en `projects/` con binds.
  → `terminal.rs` sin cambios; el `Hub` se crea en `App()` y se pasa al
  panel como argumento. Evidencia runtime pendiente de tablet.
- [x] P1.2.4 Sección **Procesos**: lista de procesos del **guest** (uProot),
  leída de `/proc` vía exec (Ubuntu Base no trae procps; sin instalar nada):
  PID, nombre, estado; refresco periódico; v1 solo lectura (matar proceso =
  después).
  *Chequeo:* test headless con ExecPort fake; evidencia en tablet contra el
  guest real.
  → `engine/src/services/process.rs` (`ProcessService::list` sobre
  `UprootExecPort`, script `sh -c` que lee `/proc/<pid>/comm` + `State:`
  de `status` con `sed`; sort por pid) + `src/processes.rs` (feed en
  hilo de fondo cada 3 s — un listing a la vez — y drenador de 500 ms en
  el hilo del engine, patrón producer/drainer de P1-T; lista
  virtualizada con carriles fijos PID/Nombre/Estado, PID monoespaciado;
  error visible cuando el guest aún no está). El chequeo headless con
  fake queda sustituido por la regla "sin tests"; evidencia en tablet
  pendiente.

**Flujo de creación punta a punta (con A1/A3) — DIFERIDO 2026-12-20**
(renumberado 2026-12-21: el número **P1.3** lo ocupa ahora "Conexión 1:1", §11;
este flujo sigue diferido al territorio "Proyectos" de la Fase 2 del maestro)

El flujo de creación con tarjetas de plantilla (Rust/TSX/Mixed), inputs de
nombre/ubicación y `ProjectCreateRequest` se difiere: la primera configuración
del usuario es bienvenida + panel (Terminal/Procesos). La creación de proyectos
vive en una futura sección "Proyectos" (territorio de la Fase 2 del documento
maestro: Explorer + detección de proyectos). Las tareas P1.3.1/P1.3.2 quedan
como estaban, pendientes de reactivar con esa sección.

- [ ] P1.3.1 Acción → `ProjectService.create_project` (fake) → `ProjectCreated`
  → bridge → señal → feedback en UI (éxito + estado loading).
  *Chequeo:* test headless end-to-end; ruta de error (`Error` event) también.
- [ ] P1.3.2 Capturas light/dark de la vista completa + Finishing checklist y
  Design review checklist de nsh.dev ejecutados y reportados.
  *Chequeo:* checklist en `DESIGN.md` con cada grupo pasada/corregida.

**Cierre de fase:** `scripts/validate-fast.sh` verde → commits commit-craft →
push → memoria actualizada.
---

## 11. P1.3 — Conexión 1:1 (Agente + Fast-Path FS + Workspace/Store)

Aprobado 2026-12-21 (plan del usuario + correcciones verificadas contra el
código). Objetivo: de "terminal funcional dentro de uProot" a **entorno de
desarrollo casi nativo** para Rust en Android: UI reactiva con sensación de
gestor real, tres planos desacoplados, workspace global de dependencias fuera
del rootfs y explorador de archivos propio.

### 11.1 Nomenclatura (corrección)

`/workspace/arpia` es la ruta del **IDE de desarrollo**, no del guest. Rutas
lógicas canónicas dentro del guest:

| Ruta lógica (guest/UI) | Ruta física (Android, privado) |
| --- | --- |
| `/` | `arpia-env/rootfs/` (hoy: `arpia-env/ubuntu/`) |
| `/workspace` | `arpia-env/projects/` (ya existe, probado P1-U.4/P1-T.6) |
| `/opt/arpia` | `arpia-env/store/` (nuevo) |
| `/root` o `/home/arpia` | dentro de `rootfs/` |

Físico: `/data/data/com.alfredourquia95.arpia/arpia-env/`. Reglas: `projects/`
y `store/` viven **fuera** del rootfs; el rootfs solo lleva sistema, config de
distro y `/var/lib/dpkg`; nunca `target/` de Cargo ni `node_modules` nativos
dentro de `store/`; `store/` particionable por `compatibility-key`
(ej. `ubuntu-noble-arm64`). Preparar recrea enlaces/montajes lógicos y perfiles
de entorno tras cada actualización de rootfs. **La UI nunca expone rutas crudas
`/data/data/...` salvo bajo demanda técnica.**

### 11.2 Los tres planos

**Plano de datos — Fast-Path FS nativo (Android/Rust).** Listados, navegación,
preview, búsqueda y `git status/diff` vía **gix** leen el rootfs/projects/store
**directo desde Android** (objetivo sub-ms, cero round-trips). Cambios observados
con **notify** sobre el storage privado (inotify del lado Android; el inotify
dentro de proot no se confía). Frontera de escritura (regla dura): lecturas y
estado git nativos; mutaciones sensibles (chmod/chown, escrituras de sistema,
git writes/hooks, apt/dpkg) **siempre vía daemon**; escrituras simples dentro de
`projects/` pueden ser nativas si no hay overlay afectando esa ruta; rutas
virtuales del kernel (`/proc /sys /dev /run`) nunca nativas — por daemon u
ocultas en el explorador; con `--upper/--lower/--ephemeral` las vistas
sistema/overlay se resuelven por daemon (uProot 0.3.4 tiene OverlayFS real —
verificado en strings del binario).

**Plano de control — daemon `arpia-agent` en el guest.** Binario Rust estático
aarch64 (musl), instalado en `/opt/arpia/bin/arpia-agent`. Responsabilidades:
`/proc` real del guest con snapshots/deltas estructurados (reemplaza el
scraping `sed` de `ProcessService`); progreso apt/dpkg normalizado a eventos;
multiplexado LSP (framing Content-Length); mutaciones FS sensibles y comandos
one-shot con semántica Linux real; supervisor de sesiones. Transporte:
**preferido stdio persistente con pipes (sin PTY)**; fallback `PtyPort` en modo
raw (`cfmakeraw`, sin eco, sin ONLCR, `setsid()`, SIGHUP ignorado) — decisión
pendiente de la verificación §11.8.1. Ciclo de vida: spawn lazy al primer uso
de control (excepción: durante Preparar para streamear progreso, con
idle-timeout); handshake idempotente `hello/hello_ack`; idle-timeout 60–120 s +
RPC `shutdown`; respawn por el motor si el pipe muere. Flags uProot recomendados
(todos **verificados** en el binario 0.3.4): `--anti-lmkd`, `--fake-ram`,
`--fake-cpus`, `--max-procs`, `--cpu-pin`, y de paso `--kill-on-exit` (mata el
árbol del guest al salir — criterio de aceptación 11.10), `--bg/--low-prio`,
`--oom-adj`, `--hard-ram`.

**Plano de ejecución — PTYs interactivos.** Terminales sobre `PtyPort` (probado
en tablet, P1-T.5/T.6), resize/kill/callback intactos; "Abrir terminal aquí"
desde el explorador abre PTY en la ruta lógica; tareas largas (cargo build/test,
apt) como one-shot controlado o tarea visible en Tasks.

### 11.3 Protocolo `arpia-agent` v1

Framing estilo LSP: `Content-Length: <N>\r\n\r\n<JSON de N bytes>`.

- Client → Guest: `hello {protocol_version, client, compatibility_key}`,
  `ping {ts}`, `proc/watch {interval_ms, include_cpu, include_mem}`,
  `apt/subscribe_progress {}`, `lsp/start|msg|stop`,
  `fs/mutate {op, path, args}`, `exec/one_shot {cmd, args, cwd, env, timeout_ms}`,
  `session/list {}`, `session/kill {pid}`, `shutdown {}`.
- Guest → Client: `hello_ack {agent_version, pid, rootfs_id, compatibility_key,
  capabilities}`, `pong {ts}`, `proc/snapshot {ts, processes[]}`,
  `proc/delta {ts, upserts[], removals[]}`, `apt/progress {phase, package,
  percent?, raw?}`, `lsp/msg {session_id, payload}`, `fs/mutate_ack`,
  `exec/result {code, stdout, stderr, duration_ms}`, `session/event`,
  `error {code, message}`.

Rendimiento/backpressure: deltas de CPU/RAM cada 300–500 ms **máximo** y solo
con la vista Tasks/Procesos visible; transiciones de estado (nace/muere)
inmediatas; nunca snapshot completo de `/proc` a 60 Hz; coalescing en el motor
antes de la UI (el bridge ya coalescea a 150 ms).

### 11.4 Arpia Store y variables globales

`store/manifest.json`: `{schema: 1, compatibility_key, toolchains{rust{channel,
path}}, paths{cargo_home, rustup_home, bin}}` bajo `/opt/arpia`. Subdirectorios:
`cargo/` (CARGO_HOME), `rustup/` (RUSTUP_HOME), `apt/` (caché .deb + lists),
`npm/`, `pip/`, `bin/` (shims), `cache/`. Perfil del guest
`/etc/profile.d/arpia.sh`: `CARGO_HOME`, `RUSTUP_HOME`, `PATH` con
`/opt/arpia/bin:/opt/arpia/cargo/bin`, `NPM_CONFIG_CACHE`, `PIP_CACHE_DIR`.
APT: solo caché compartida (`Dir::Cache::archives /opt/arpia/apt/archives`,
pkgcache/srcpkgcache vacíos); el estado dpkg permanece en rootfs. Concurrencia:
apt serializado con lock/cola en el daemon; cargo ya lockea CARGO_HOME; evitar
escrituras simultáneas conflictivas sobre `store/`.

### 11.5 Explorador estilo Files (P1.3b)

Barra lateral: Ubuntu Root (`/`), Workspace (`/workspace`), Arpia Store
(`/opt/arpia`), Home del guest, Papelera/Temporales, (opcional) almacenamiento
compartido solo import/export. Mínimo: breadcrumbs con copiar ruta lógica/física;
listado perezoso (tamaños `du` bajo demanda); búsqueda por scope; lista/cuadrícula;
selección múltiple; copiar/mover/renombrar/papelera/comprimir/permisos (vía
daemon); preview nativo (texto, Markdown, JSON, Cargo.toml, imágenes); espacio
libre/total + tamaños de projects/store/rootfs; estado git por proyecto (gix);
"Abrir terminal aquí", "Compilar/Probar", "Abrir en editor". Seguridad:
ocultar/delegar `/proc /sys /dev /run`; sin borrado recursivo sobre rootfs/ sin
confirmación y vía daemon; aviso si `store/` cambia de compatibility_key.

### 11.6 Recursos y rendimiento

Limpieza por categorías desde UI (cargo cache, apt archives, npm/pip cache;
nunca toolchains en uso). Tabla de procesos: PID, nombre, CPU %, memoria
PSS/RSS, estado, kill. Sesión PTY asociada a su árbol `libuproot.so → shell →
tarea`. Perfil release: `lto`, `codegen-units = 1` (evaluar mimalloc/jemalloc —
verificar compatibilidad Android antes de adoptar). **Matiz real-vs-fake:** con
`--fake-ram/--fake-cpus` el guest * cree* que tiene otros recursos; la RAM/CPU
**real** del dispositivo se lee nativo desde `/proc` de Android — la vista
Recursos muestra ambas y lo etiqueta.

### 11.7 Fases (corrección de alcance: el plan original era monolítico)

- **P1.3a Cimientos — HECHA 2026-12-21 (evidencia tablet):** verificaciones
  §11.8 + `PipePort`/`agent.rs` (cliente del protocolo: framing, hello/ping) +
  crate `arpia-agent` (/proc snapshot+deltas, ping, exec one-shot) +
  `core/src/path_resolver.rs` + `core/src/store.rs` + layout store + enlaces
  Prepare + vista Diagnóstico (5 chequeos en la app).
- **P1.3b Superficies — EN CURSO 2026-12-21:** tanda 1: huecos de
  contrato resueltos (`hello`/`hello_ack`/`error` con `id` de correlación,
  `exec/result.killed` distingue timeout de señal, `proc/delta` sale de la
  ruta de correlación, validación de compatibility_key decidida en el
  cliente) + `services/proc_feed.rs`: conexión persistente al daemon con
  respawn y backoff (1 s →×2 → tope 30 s; prerequisitos faltantes reintentan
  cada 5 s) y tabla de procesos por `proc/watch` real (500 ms, cpu+mem) que
  reemplaza el scrape sed (`services/process.rs` eliminado); vista Procesos
  con columna CPU%. Tanda 2: columna **RAM** (RSS real del daemon) y cierre
  de procesos — `proc/kill` nuevo en el contrato (kill(2) con validación de
  init/propio/señal), botón ✕ por fila con confirmación de dos toques.
  Falta: Explorador (FS nativo + notify + gix), kill de sesión con árbol,
  RAM libre/total real.
- **P1.3c Avanzado:** LSP (rust-analyzer) + progreso apt en UI + limpieza de
  cachés + perfiles de recursos uProot + DiffView/Issues.

### 11.8 Verificaciones previas (obligatorias antes de codificar UI/protocolo)

1. **Stdio persistente sin PTY — RESUELTO 2026-12-21 (GO, evidencia de fuente):**
   uProot 0.3.4 **no toca el stdio del guest** (los fds 0/1/2 se heredan tal
   cual; el código TTY-específico en `main.c:4069-4080` es aditivo — solo si el
   fd 0 ya es un TTY). El modelo de procesos es supervisor persistente
   (`run_subreaper_supervisor`, `main.c:233-405`): el árbol `app → supervisor →
   guest` vive mientras viva el comando del guest, y el supervisor **reenvía
   señales** (SIGHUP/INT/QUIT/USR1/USR2/TERM/WINCH) al guest. Consecuencias:
   - `PipePort` = misma `argv()` del exec one-shot + `Stdio::piped()` + `Child`
     retenido + hilo lector. **No** hay flag de sesión: un comando largo es la
     sesión.
   - **Matar = SIGTERM al supervisor** (nunca SIGKILL primero: el supervisor
     moriría sin reenviar y el guest quedaría huérfano vivo) → el agente sale →
     `--kill-on-exit` barre el árbol.
   - **No hay `PR_SET_PDEATHSIG`**: si la app muere, el árbol queda huérfano con
     los pipes muertos (EOF/EPIPE) — el agente debe auto-terminarse en
     EOF/EPIPE y el motor respawnear.
   - `--anti-lmkd` **sacrifica al guest** (oom_score_adj +500 del guest para
     proteger al host; `main.c:2079-2095`) — posponer hasta medir; `--bg`
     añade latencia (SCHED_BATCH + nice 10) — no para un daemon RPC.
   - qrush-ide no tiene patrón de agente (solo one-shot + PTY): Arpía es la
     primera; el repo fuente quedó en `/tmp/uproot-src` (sesión 2026-12-21).
   - Fallback PTY raw: **descartado** salvo que falle la verificación de tablet.
2. **Supervivencia en background (tablet):** daemon sobrevive detach + pantalla
   apagada; LMK de Android y el *freezer* de apps cached (Android 12+) no los
   cubre uProot — medir oom_score_adj heredado y posible foreground service.
3. **Latencia real (tablet):** FS nativo (listado/lectura projects/store), RPC
   ping/pong sostenido N minutos al daemon, one-shot (`cargo --version`,
   `rustc --version`). Con pipes, stdout del guest es de buffer completo — el
   agente debe flush por mensaje (`setvbuf`/flush explícito).
4. **Mapeo de rutas:** `/workspace ↔ projects`, `/opt/arpia ↔ store`; symlinks y
   permisos POSIX.
5. **Progreso APT:** ¿daemon lanza apt por PTY interno (parsear Get:/Unpacking/
   Setting up) o complemento con `dpkg.log`?
6. **Escalera de kill (tablet):** SIGTERM al supervisor termina el árbol
   completo y `--kill-on-exit` barre nietos (apt/cargo del daemon); medir qué
   queda si se SIGKILL-ea el supervisor.
7. **Hijos del daemon (tablet):** exec de procesos guest desde el daemon
   long-lived (superficie nueva frente al one-shot).
8. **App muerta (tablet):** confirmar que supervisor+guest quedan huérfanos
   vivos y el agente sale en EOF/EPIPE; decidir recolección al respawn.

### 11.9 Entregables

- `engine/src/infra/uproot.rs`: sesión persistente (pipe o PTY raw) + flags
  de recursos. `engine/src/infra/agent.rs`: cliente del protocolo (framing,
  reconexión, respawn).
- **`arpia-agent`**: nuevo binario Rust estático para el guest — /proc, apt
  progress, LSP, fs/mutate, exec/one_shot.
- `core/src/path_resolver.rs` (lógico ↔ físico), `core/src/store.rs`
  (manifest, limpieza, compatibility_key) — puros, sin IO ni NSH.
- Vistas Tasks/Procesos y Explorador; Flujo Preparar (enlaces + perfil +
  toolchain); Flujo Probar (cargo build/test → Output/Issues/Tasks).

### 11.10 Criterios de aceptación

- Explorador en `/workspace` y `/opt/arpia` fluido (sub-ms listados nativos).
- Tasks/Procesos con datos reales del guest ≤ 500 ms, deltas, sin polling agresivo.
- `cargo --version`, `rustc --version` y `apt update` usando `/opt/arpia` como
  store global.
- Proyecto en `/workspace/demoapp` compila dentro de uProot y su salida se
  refleja en la UI.
- Matar una sesión desde la UI termina su árbol y no deja `libuproot.so`
  huérfanos (`--kill-on-exit` + supervisor).
- Reemplazar `rootfs/` no borra `projects/` ni `store/`.

### 11.11 Decisiones tomadas (2026-12-21)

- **D1 Distribución del agente:** cross-compile musl aarch64 en CI y embeber
  como asset del engine (mismo patrón que `uproot-aarch64`), versionado con la
  app; alternativa descartada: descarga en Prepare (red en el arranque).
- **D2 Migración:** no romper lo probado — `nsh/` se queda donde está; `store/`
  se agrega en paralelo (migración suave en Prepare, no reubicar el toolchain).
- **D3 Recursos:** la vista Recursos mezcla real (Android `/proc`) vs visible-en-
  guest (`--fake-*`) y lo etiqueta.
- **D4 Transporte del agente — RESUELTO 2026-12-21 con evidencia (§11.8.1):**
  pipes persistentes **GO** (uProot no toca el stdio del guest; supervisor
  reenvía señales). Kill = SIGTERM al supervisor; `--kill-on-exit` siempre;
  `--anti-lmkd`/`--bg` pospuestos hasta medición en tablet; agente se
  auto-termina en EOF/EPIPE (no hay PDEATHSIG). Fallback PTY raw descartado.

---

## 12. P1.4 — Núcleo medible (2026-12-21)

Contexto: la verificación en tablet (APK tanda 3) muestra que el conteo de
procesos y la medición de RAM funcionan, pero: (a) matar un `bash` de ~4 MB
desde la UI no hace nada, (b) aparecen tres `libuproot.so` que no se pueden
cerrar, (c) el consumo propio de Arpía no se ve separado del resto. Son
problemas reales de **medición y clasificación** que bloquean el explorador
Files. Decisión del usuario (2026-12-21): atacar toda debilidad encontrada,
documentar con métricas reales guardadas, e iterar desde shell.

### Regla de la serie

**Cada resultado medible suma 1** a la serie: P1.4.0, P1.4.1, … Cada
incremento cierra con:

1. métricas reales guardadas en `metrics/` (JSONL, generadas por
   `arpia-inspect`; la GUI sin GUI — si falta el subcomando, se añade),
2. entrada en TRABAJO.md con los números y la conclusión (nada de impresiones),
3. gates verdes (`cargo check`, `scripts/validate-fast.sh`).

### Herramienta: `arpia-inspect` (bin del engine, P1.4.0)

CLI headless que captura datos de host y de guest **sin NSH ni tablet**,
reutilizando el mismo stack que la app (`UprootExecPort` + `PipeSession` +
contrato del protocolo), así lo que se mide aquí es lo que corre allí.

**Reemplaza a la GUI para medir datos reales.** Es la vía obligatoria para
medir un cambio de lógica antes de empujar el APK: no se sustituye por
`validate-fast` ni por tests de UI; si una métrica no tiene subcomando, se
añade al CLI en vez de saltar la medición. Lo que se expone aquí es lo que ve
la tablet.

- `procs` — tabla de procesos del host con RSS, CPU% y clasificación.
- `mem` — meminfo + RSS agregado por clase (atribución).
- `tree` — cadenas ppid de procesos uproot/daemon/app/tool.
- `kill <pid>` — señal tipada con verificación de muerte (sondeo /proc).
- `guest` — daemon real bajo uProot: hello_ack, snapshot, meminfo del guest,
  diff de pids host↔guest (¿namespace compartido?) y kill con verificación
  por deltas (`--kill PID`).

Flags: `--json` (machine-readable) y `--save ARCHIVO` (ledger JSONL de
métricas en `metrics/`).

### Incrementos

- **P1.4.0 — Herramienta de medición** (`arpia-inspect`): subcomandos
  anteriores + ledger. Criterio: métricas de host guardadas en `metrics/` y
  intento de guest real en esta VM (documentar si el daemon aborta bajo
  uProot en host x86/arm).
- **P1.4.1 — Diagnóstico de kill**: reproducir en modo `guest` el caso
  "bash 4 MB no muere" y el de `libuproot.so`; identificar si la señal
  llega, quién la ignora y si los pids se traducen (namespace) o se
  comparten. Criterio: causa documentada con métricas.
- **P1.4.2 — Clasificación y atribución**: etiquetar cada fila de la tabla
  (proceso guest / uProot / daemon / app misma) con ppid+cmdline; mostrar el
  consumo propio de Arpía separado. Criterio: fila app visible, cero filas
  sin clasificar.
- **P1.4.3 — Telemetría de memoria del guest**: el daemon muestrea
  `MemAvailable`/`MemTotal` y la UI muestra presión de RAM. Criterio: número
  visible que coincide con `/proc/meminfo`.
- **P1.4.4 — Kill endurecido**: `start_time` en `ProcessInfo` (anti-TOCTOU),
  feedback por fila ("señal enviado", "sigue vivo → SIGKILL"), limpieza de
  `confirm` rancio.
- **P1.4.5 — Núcleo tipado**: vocabulario de eventos único, resultados con
  código+correlación, contención de pánico en hilos (pánico → reconexión,
  nunca congelación silenciosa).
- **P1.4.6 — Separación app/engine**: fachada `ArpiaCore` en el engine
  (todo el estado y los hilos), app = proyección pura; seam `FakeAgentClient`.
- **P1.4.7 — Política de memoria**: límites de spawn (RLIMIT/cgroup),
  watermark de `MemAvailable` → aviso → escalada, tope de sesiones de terminal.

El explorador Files solo avanza después de cerrar P1.4.1–P1.4.3 con métricas.
