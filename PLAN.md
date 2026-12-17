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
- Las deps `nsh-*` se mantienen **siempre** en la versión del `nsh` instalado (0.9.0);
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

CI (`.github/workflows/build-android.yml`, plantilla de qrush-ide): un solo job que
compila y empaqueta el APK arm64 firmado (secrets `KEYSTORE_BASE64`, `KEYSTORE_PASS`,
`KEY_ALIAS`); en tags `v*` publica release con APK + `latest.json` para el updater.
Sin job de validación: la validación es local con el gate de arriba.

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