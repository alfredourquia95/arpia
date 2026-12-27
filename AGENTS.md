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
   (`*.md`, `metrics/`) con `[skip ci]` en el asunto — el workflow lo respeta
   con una condición a nivel de job (Actions no lo soporta de forma nativa).
2. **Una rama por entregable**: `feat/p1.4.3-guest-ram`, `fix/…`, `chore/…`,
   `docs/…`. 1 rama = 1 PR = 1 resultado medible (+1 al ledger). **WIP = 1**:
   una rama/PR abierto a la vez; antes de cada push,
   `git fetch origin main && git rebase origin/main` (una rama detrás de main
   pagó un CI extra de ~13 min en el PR #6; gh 2.45 no tiene `pr update-branch`).
3. **Ciclo local**: implementar → `scripts/validate-fast.sh` →
   `cargo build --workspace` (el build pelado NO recompila los bins del
   engine) → ledger +1 → gates `commit-craft` (secret_gate + message_linter,
   asunto < 72 chars) → commit → `scripts/pre-pr.sh` (rama al día, `build` si
   toca app, ledger/TRABAJO, validate-fast) → push de la rama (rebase antes
   si main avanzó).
4. **PR a main** con la plantilla (checklist partido por nivel). El CI
   (`pull_request`) construye el APK firmado → el socio lo side-load en
   tablet y prueba **antes** de mergear. `concurrency` cancela runs viejos de
   la misma rama PR; las descargas de NSH en CI se verifican por SHA-256.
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
   Los PRs de código deben mostrar su run `pull_request` automáticamente;
   si no aparece, mismo remedio y anotar la observación en TRABAJO.md.
   **Regla anti-`--admin`:** si mergeamos con `--admin` dos veces por la
   misma causa, eso **no es un workaround, es un bug del flujo** y se arregla
   el flujo. Pasó de verdad: la protección pedía el check `build` y la matrix
   emite `build (arm64-v8a)`; el PR #2 entró con `--admin` y el desajuste
   pasó invisible dos ciclos hasta que el PR #3 quedó `BLOCKED` con el CI en
   verde.
7. **Number de build**: todo PR que cambie código del app sube `build` en
   `nsh.json` (+1 sobre main). Si hay dos PRs abiertos con cambio de app, el
   segundo rebasa main y vuelve a subir el número.
8. CI verde en main = APK aceptado como referencia. Un APK instalado puede no
   mostrar el cambio hasta **reinstalar** en la tablet (verificado 2026-12-25).
9. **Al aceptar el APK en tablet → tag + release.** El artifact del CI caduca
   (~90 días); la referencia permanente es el GitHub Release. Pre-1.0 la
   versión visible es `0.x.y` y el tag coincide con `nsh.json` `version`
   (`v0.1.0`; 1.0.0 se reserva para el MVP usable — decisión del socio
   2026-12-27). Cambiar `version`/metadata del APK también sube `build` +1.
   Subir `version` en `nsh.json` (semver) para el próximo release si hace
   falta, y etiquetar el **merge commit del PR** (no un commit docs de cierre):
   `git tag -a vX.Y.Z <sha> -m "Arpia vX.Y.Z" && git push origin vX.Y.Z`.
   El tag dispara `release-checks` (`nsh test`, RustSec, firma del APK) y
   publica el release con el APK + su `.sha256`. (`nsh update-manifest` queda
   para cuando `nsh.json` tenga `"updater"`; sin esa clave falla.) Un
   tag siempre construye aunque el commit etiquetado lleve `[skip ci]`.

## Ritmo adaptativo por tipo de tarea

El coste de una tarea no lo marca el ciclo (rama → gates → CI → PR son coste
fijo, ~10 min): lo marca cuánta **investigación** se le mete. Se clasifica al
empezar y el nivel se anota en una línea del PR.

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
- **Sin tests nuevos en los crates de Arpía** (regla del socio, 2026-12-18):
  solo checks — `validate-fast.sh`, `arpia-inspect` (kill-lab, queue-lab,
  cpu-burn, watch) y escenarios smoke. `nsh/` (vendor) conserva los tests
  upstream propios.
- **La documentación se sostiene con checks, no con disciplina**: lo que se
  pueda verificar máquina, va al gate (`scripts/check-map-paths.py` verifica
  que `MAPA.md` no apunte a archivos borrados; `scripts/check-nsh-version.sh`
  cruza las superficies de versión de NSH; `scripts/pre-pr.sh` chequea rama
  al día, bump de build y ledger). Todo check nuevo se prueba en **rojo**
  antes de confiarse: inyectar el error y ver que el gate lo pilla.
- **Cierre documental único por PR/sesión** (no por paso): el ledger es la
  evidencia primaria, `TRABAJO.md` resume y el cuerpo del PR enlaza la fila;
  no repetir la misma fila en tres sitios. Los docs sueltos van en un push
  `[skip ci]` al cerrar, no en goteo por commit.
- Iteración headless antes que APK: `arpia-inspect` contra el agente real por
  stdio. **Un APK de aceptación por ciclo, nunca por iteración.**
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
- Re-proponer decisiones rechazadas (kill desde host, un-toque, remoción
  optimista de filas, mirroring de tablet — ver TRABAJO.md y ADRs).
- Cambiar versiones de nsh por una sola superficie: son 5 (Cargo.toml,
  toolchain.rs, CI, nsh.json build, checkout local) —
  `scripts/check-nsh-version.sh` verifica las de versión NSH en
  `validate-fast.sh`, y `scripts/pre-pr.sh` vigila el `build` de la app.

## Continuidad de sesión

El IDE jcode se cierra y las sesiones se pierden: dejar `TRABAJO.md` con el
trabajo en progreso y el siguiente paso concreto antes de terminar. Para
handoffs largos, `session-handoff`. Las credenciales de `gh` viven fuera del
repo (PAT del socio en `~/.git-credentials` → `GH_TOKEN`); nunca en el repo.