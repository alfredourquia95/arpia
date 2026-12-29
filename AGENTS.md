# AGENTS.md — Cómo trabajamos en Arpía

Metodología codificada para cualquier agente (Ante, jcode, Codex…) o persona que
colabore en este repo. **Leer antes de tocar nada.** Documento vivo: los cambios
de la metodología se proponen en PR; los **irreversibles** quedan además como
ADR en `docs/adr/` (criterio abajo).

**Cuándo hace falta un ADR** — solo si la decisión es **difícil de revertir**:
cierra una opción para siempre, cambia un contrato con alguien de fuera, o
deshacerla cuesta trabajo/dinero real. Todo lo demás (una convención, una
herramienta, un ajuste de flujo) se anota aquí + `TRABAJO.md` + ledger, y se
corrige sobre la marcha si sale mal. El ADR no es peaje de paso: exigir uno
por cambio trivial convierte la metodología en burocracia y la gente deja de
escribirlo.

## Qué es Arpía

Gestor visual de procesos para Android (UI NSH + guest uProot con Ubuntu),
pensado como experimento que será un futuro IDE. Cuatro crates con regla de
dependencia inward: `src/` (UI) → `engine/` (casos de uso + adaptadores) →
`core/` (dominio y puertos); `agent/` corre dentro del guest. `core/` y
`engine/` **no** dependen de NSH (PLAN.md §2/§4). Navegación: **`MAPA.md`**.

## Documentos vivos

| Archivo | Para qué |
|---|---|
| `TRABAJO.md` | Estado actual y trabajo en progreso — el primero que se lee al arrancar una sesión. **Corto a propósito** (~75 líneas) |
| `docs/historial/` | Historia por fases archivada: lo que se saca de `TRABAJO.md` al cerrar una fase (nada se borra) |
| `MAPA.md` | Grafo del proyecto: módulo → archivos, "toco X → voy a Y". **Se actualiza en todo PR que mueva funcionalidad** (ítem del checklist) |
| `metrics/*.jsonl` | Ledger: cada resultado medible suma +1 con comando, payload y veredicto |
| `FUTURO.md` | Ideas futuras (teoría, sin aprobar hasta que el socio diga ok) |
| `docs/adr/` | Decisiones irreversibles, numeradas, con contexto y alternativas rechazadas |
| `PLAN.md`, `DESIGN.md`, `proyecto-arpia.txt` | Plan normativo, diseño y fuente de verdad |

## Flujo git (main siempre lista)

1. **`main` nunca recibe push directo.** Excepción: commits docs-only
   (`*.md`, `metrics/`) con `[skip ci]` en el asunto — GitHub omite el run
   nativo de `push` (verificado 2026-12-27: `c7f346b`/`ad5d954` → 0 runs). El
   workflow además tiene una condición job-level redundante. **No taggear un
   commit con `[skip ci]`**: el skip nativo también aplicaría al push del tag;
   taggear siempre el merge commit (sin skip) del PR de release. **Ojo con el
   squash merge**: copia los mensajes de los commits de la rama al cuerpo del
   commit de `main`; si alguno lleva `[skip ci]`, GitHub omite el run de `main`
   (pasó en PR #11, 2026-12-28; remedio:
   `gh workflow run build-android.yml --ref main`). Ningún commit de rama debe
   llevar `[skip ci]` si se va a integrar por squash.
2. **Una rama por entregable**: `feat/p1.4.3-guest-ram`, `fix/…`, `chore/…`,
   `docs/…`. 1 rama = 1 PR = 1 resultado medible (+1 al ledger). **WIP = 1**.
   **Fase laboratorio (2026-12-27): para ver un cambio no hace falta abrir PR** —
   cada push a una rama dispara `build (arm64-v8a)` y sube el artifact
   `arpia-apk-arm64-v8a` (versionName `<nsh.json version>-lab.<run>`,
   versionCode=`<run>`, más un archivo de build info con commit+SHA-256). Se
   side-loadea en tablet, se itera con más pushes y el PR se abre cuando el
   APK ya pasó la tablet, para integrar a main. Un push nuevo cancela el run
   anterior de la misma rama.
3. **Ciclo de laboratorio (iterar un cambio en tablet)**: implementar →
   **si toca lógica (`engine/`/`core/`/`agent/`), medir con `arpia-inspect`
   contra el agente real** (es la GUI sin GUI: reemplaza a la interfaz para
   obtener datos reales; si falta el subcomando, se añade y se mide — un test
   de UI no lo sustituye) → `scripts/validate-fast.sh` (o al menos
   `cargo check`) → gates `commit-craft`
   (`secret_gate` + `message_linter`, asunto < 72 chars) → commit → push de la
   rama → artifact `arpia-apk-arm64-v8a` → probar en tablet. En estas
   iteraciones **no** hace falta abrir PR ni actualizar ledger/MAPA/TRABAJO por
   cada push; un preview en caliente tarda ~3 min. Al integrar (abrir PR):
   actualizar ledger + MAPA + TRABAJO, `scripts/pre-pr.sh` (rama al día con
   main, recordatorios, validate-fast), push final, revisión y merge squash.
   Si main avanzó, `git fetch origin main && git rebase origin/main` antes del
   push final (gh 2.45 no tiene `pr update-branch`).
4. **PR a main** con la plantilla cuando corresponda integrar (para T2, tras la
   prueba en tablet). No hay trigger `pull_request`: el run `push` del HEAD es
   el check `build (arm64-v8a)` que exige la protección de main (un solo build
   por commit). `main` reconstruye en segundo plano como APK de referencia y
   siembra la caché sccache por defecto que reutilizan las ramas. Las descargas
   de NSH en CI se verifican por SHA-256.
5. **Revisión**: `pr-review-expert` sobre el diff en todo PR;
   `adversarial-reviewer` en los grandes (>~300 líneas) o sensibles (kill,
   pipes, framing, contenedor). MUST FIX se resuelven antes del merge.
6. **Merge: squash** (`gh pr merge <n> --squash --delete-branch`). Historia
   lineal; el título es un conventional commit. El detalle de fase vive en
   TRABAJO.md y el ledger, no en la historia de git. Tras el merge,
   **verificar que el run de main exista** (`gh run list --branch main`): el
   squash-merge del 2026-12-26 (PR #2) NO disparó el push trigger
   (0 check-suites — anomalía de plataforma en ventana de API inestable) →
   si falta, dispatch manual `gh workflow run build-android.yml --ref main`.
   Los PRs de código deben mostrar el run `push` de su HEAD en verde (mismo
   SHA que construyó el APK); si no aparece, mismo remedio y anotar la
   observación en TRABAJO.md.
   **Regla anti-`--admin`:** si mergeamos con `--admin` dos veces por la
   misma causa, eso **no es un workaround, es un bug del flujo** y se arregla
   el flujo. Pasó de verdad: la protección pedía el check `build` y la matrix
   emite `build (arm64-v8a)`; el PR #2 entró con `--admin` y el desajuste
   pasó invisible dos ciclos hasta que el PR #3 quedó `BLOCKED` con el CI en
   verde.
7. **Versión/build del APK**: el CI los fija con `nsh package --app-version/--build`.
   En ramas, preview `<nsh.json version>-lab.<run_number>` con
   `versionCode=<run_number>`; en tags, `versionName=<tag sin v>` (debe
   coincidir con `nsh.json version`) y `versionCode=<run_number>`. `<run_number>`
   es monótono → el APK instala como update en tablet sin editar `nsh.json`.
   `nsh.json` `build` queda solo para builds locales y **no se sube por PR**
   durante la fase laboratorio.
8. CI verde en main = APK de referencia (reconstruido en segundo plano; no
   bloquea el merge). Un APK instalado puede no mostrar el cambio hasta
   **reinstalar** en la tablet (verificado 2026-12-25).
9. **Release/tag en pausa durante la fase laboratorio (decisión del socio
   2026-12-27).** Arpía aún no es MVP estable: no taggear ni publicar releases
   por ahora; los APKs de preview viven en el artifact del run (~90 días).
   `v0.1.0` queda como primer release de referencia. Cuando el socio declare
   MVP estable: etiquetar el **merge commit del PR** (no un commit docs de
   cierre) con `vX.Y.Z` igual a `nsh.json version` (pre-1.0: `0.x.y`; `1.0.0`
   reservada al MVP usable):
   `git tag -a vX.Y.Z <sha> -m "Arpia vX.Y.Z" && git push origin vX.Y.Z`.
   El tag dispara `release-checks` (`nsh test`, RustSec, firma del APK) y
   publica el release con el APK + su `.sha256` usando el perfil release (LTO)
   original. (`nsh update-manifest` queda para cuando `nsh.json` tenga
   `"updater"`; sin esa clave falla.) **No taggear un commit con `[skip ci]`**:
   GitHub omite también el run del push del tag; taggear el merge commit del PR
   (sin skip).

## Ritmo adaptativo por tipo de tarea

El coste de una tarea no lo marca el ciclo (~3 min de preview en caliente,
~11 min el primer build frío que siembra caché): lo marca cuánta
**investigación** se le mete. Se clasifica al empezar y el nivel se anota en
una línea del PR.

| Nivel | Qué es | Ciclo | Investigación |
|---|---|---|---|
| **T1** | docs, metadata, assets, bumps | rama + PR + CI, cuerpo mínimo, sin revisión extra | ninguna — si hay que averiguar algo, ya es T2 |
| **T2** | código acotado (<~300 líneas, sin tocar kill/pipes/framing/contenedor) | ciclo completo, **una** revisión | acotada: dos intentos y paro |
| **T3** | grande (>~300 líneas) o sensible | ciclo completo + `adversarial-reviewer` + ADR si es irreversible | libre, pero los hallazgos se escriben en `MAPA.md` |

El checklist del PR está partido por nivel (`pull_request_template.md`): T1
solo lo común; T2 añade ledger/MAPA/CI/revisión/tablet; T3 suma
`adversarial-reviewer`, ADR si aplica y, en kill/pipes/framing/contenedor, el
smoke headless canónico `bash scripts/smoke/run.sh` (salida en el ledger).

**Tres reglas de gasto, válidas en todos los niveles:**

1. **Un número por decisión.** Se mide para decidir, no para documentar. Si la
   medición no cambia el camino, no vale el tiempo.
2. **No re-derivar conocimiento.** Lo que se averigüe (de NSH, de Android, de
   una API) se escribe en `MAPA.md` §5 la misma sesión: la siguiente sesión no
   debería volver a pagarlo.
3. **Dos intentos y paro.** Si un enfoque falla dos veces, se reporta el
   bloqueo en vez de inventar un tercero.

Comprobar capacidades **antes** de implementarlas (`command -v`, importar la
librería): si falta una herramienta, diseñado alrededor en vez de
reimplementarla. NSH ya escala, ya rasteriza SVG y ya reparte densidades —
casi nunca hace falta construirla fuera.

Y una de proceso: **no se espera el CI en bloque** cuando hay otra cosa que
hacer — se señala el run y se sigue.

## Medición y pruebas

- **Cada resultado medible suma +1**: fila en `metrics/<fase>-<fecha>.jsonl`
  (`cmd`, `payload`, `verdict`, `ts_ms`) + mención en TRABAJO.md. Lo que no se
  midió, no existe.
- **`arpia-inspect` es la GUI sin GUI**: reemplaza a la interfaz para medir
  datos reales de host y guest en el terminal, con el mismo stack que la app
  (`UprootExecPort` + `PipeSession` + contrato del protocolo); su salida es la
  verdad operativa y lo que expone es lo que verá la tablet. Ante un cambio de
  lógica se mide ahí **antes** de empujar el APK; si la métrica no tiene
  subcomando, se añade al CLI en vez de saltar la medición. Los tests headless
  de UI (`nsh-testing`) cubren la UI, no sustituyen esta medición.
- **Sin tests nuevos en los crates de Arpía** (regla del socio, 2026-12-18):
  solo checks — `validate-fast.sh`, `arpia-inspect` (kill-lab, queue-lab,
  cpu-burn, watch, host-cpu, daemon…) y escenarios smoke. `nsh/` (vendor)
  conserva los tests upstream propios.
- **La documentación se sostiene con checks, no con disciplina**: lo que se
  pueda verificar máquina, va al gate (`scripts/check-map-paths.py` verifica
  que `MAPA.md` no apunte a archivos borrados; `scripts/check-nsh-version.sh`
  cruza las superficies de versión de NSH; `scripts/pre-pr.sh` chequea rama
  al día, recordatorios de ledger/TRABAJO y validate-fast). Todo check nuevo se prueba en **rojo**
  antes de confiarse: inyectar el error y ver que el gate lo pilla.
- **Cierre documental único por PR/sesión** (no por paso): el ledger es la
  evidencia primaria, `TRABAJO.md` resume y el cuerpo del PR enlaza la fila;
  no repetir la misma fila en tres sitios. Los docs sueltos van en un push
  `[skip ci]` al cerrar, no en goteo por commit.
- Iteración headless antes que APK cuando el problema sea de lógica:
  `arpia-inspect` contra el agente real por stdio es la GUI sin GUI y
  reemplaza a la interfaz para medir datos reales — no es opcional ni se
  sustituye por `validate-fast` ni por tests de UI. Para cambios de UI o
  visuales, el APK preview por push es la vía de iteración en la fase
  laboratorio.
- Entorno: `jobs = 4` global en `~/.cargo/config.toml` (NO prefijar
  `CARGO_BUILD_JOBS`); perfil dev `debug = 1`; sccache como `RUSTC_WRAPPER`
  global; los builds comparten RAM con jcode y el LMK de Android puede matar
  procesos (y sesiones).

## Skills por momento

| Momento | Skill |
|---|---|
| Planificar | `spec-driven-workflow`, `prd`, `rice` |
| UI NSH | `nsh` (APIs) + `nsh-design-guides` (**normativa**, leer antes de tocar UI) + `design-system` |
| Rust | `rust-skills`, `minimalist`, `karpathy-coder` |
| Pre-commit | `commit-craft`, `karpathy-check`, `git-workflow-and-versioning` |
| PR | `pr-review-expert`, `adversarial-reviewer` |
| Paralelo | `git-worktree-manager` (1 agente = 1 worktree = 1 rama) |
| Handoff | `session-handoff` + TRABAJO.md |

## Nunca

- Comitear `nsh/` (gitignored; el CI lo reconstruye del tag v0.11.1 +
  `patches/nsh-ime.patch` — quitar el parche solo cuando upstream arregle el
  bug IME, marker de verificación: `Rewrite vs reset`).
- Pushear directo a main (salvo la excepción docs-only `[skip ci]`).
- **Descargar el APK del CI**: se encarga el socio (regla 2026-12-26). El agente
  señala el run y el artifact `arpia-apk-arm64-v8a` y sigue.
- Mergear con CI rojo o MUST FIX abiertos.
- **Taggear o publicar release durante la fase laboratorio** (hasta que el
  socio declare MVP estable).
- Re-proponer decisiones rechazadas (kill desde host, un-toque, remoción
  optimista de filas, mirroring de tablet — ver TRABAJO.md y ADRs).
- Cambiar versiones de nsh por una sola superficie: son 5 (Cargo.toml,
  Cargo.lock, toolchain.rs, CI, checkout local) —
  `scripts/check-nsh-version.sh` verifica las de versión NSH en
  `validate-fast.sh`; `scripts/pre-pr.sh` ya no vigila el `build` de la app
  (lo fija el run number en CI).

## Continuidad de sesión

El IDE jcode se cierra y las sesiones se pierden: dejar `TRABAJO.md` con el
trabajo en progreso y el siguiente paso concreto antes de terminar. Para
handoffs largos, `session-handoff`. Las credenciales de `gh` viven fuera del
repo (PAT del socio en `~/.git-credentials` → `GH_TOKEN`); nunca en el repo.