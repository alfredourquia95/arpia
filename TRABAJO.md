# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo), a `proyecto-arpia.txt` (fuente de verdad) y a `FUTURO.md` (futuras implementaciones aún no comprometidas).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## Estado actual (2026-12-27): **proceso simplificado + Release v0.1.0 CERRADOS**

- **Release v0.1.0 publicado**:
  https://github.com/alfredourquia95/arpia/releases/tag/v0.1.0 — tag `v0.1.0`
  sobre `e59b5b0` (PR #9, squash): `nsh.json` `version: 0.1.0`, `build: 5`
  (versionName/versionCode; mismo código del build 4 aceptado en tablet).
  Assets `arpia-v0.1.0-arm64-v8a.apk` (9,979,577 B) + `.sha256`
  (`b2af776a…`). Runs: tag `52115051117` ✓ (build 10m56s, release-checks
  14m45s; `nsh test` 11m08s con caché), main `52115034933` ✓ (9m35s).
- El socio señaló que `1.0.0` era pronto: se retiraron el Release y el tag
  `v1.0.0`; regla pre-1.0 (`0.x.y`, tag = versión de `nsh.json`) en AGENTS.md.
- Proceso (PR #7 `36eec52`, WIP=1 + checks + release por tag) y fix del smoke
  (`App.test.tsx`, PR #8 `14c559f`) cerrados. Detalle:
  [`docs/historial/2026-12-27-proceso-release.md`](docs/historial/2026-12-27-proceso-release.md)
  y `metrics/proceso-20261227.jsonl`.
- **Antes (2026-12-26):** icono adaptativo CERRADO (`c31a54f`, build 4
  aprobado en tablet); nsh 0.11.1 CERRADO (`72b83b2`); metodología
  colaborativa activa (PR #2 `f55fb3b`).

**Siguiente paso del proyecto (sin asignar):** P1.4.3 (guest RAM) u otra cosa que decida el socio — ver `FUTURO.md` y `PLAN.md`. Nada queda colgado de este ciclo.

### nsh 0.11.1 — cómo cerró (2026-12-26)

- **Merge**: `gh pr merge 3 --squash --delete-branch` → `72b83b2` en main.
  **Sin `--admin`**: el fix del contexto del check requerido (abajo) dejó el
  PR `CLEAN` con el CI en verde.
- **Run de main**: `51975243290` **success** 17m21s, trigger `push` —
  **disparó solo**, a diferencia del squash-merge del PR #2, que no creó run
  (la anomalía de plataforma anotada en AGENTS.md §6). O sea: el remedio por
  dispatch manual no hizo falta este vez.
- **Aceptación**: el socio probó el APK en tablet y dio el visto bueno.
- **CI en la rama**: 4 runs, todos success (15m14s, 6m25s, 6m23s, 5m9s); el
  APK mide ~9,859,79x B en todos (mismo binario salvo timestamp, ±5 B).
  +168 KB vs los 9,691,476 del build 2.
- **Aprendizado de plataforma**: en `pull_request` el `paths-ignore` se
  evalúa sobre el **diff total del PR**, no sobre el push → un commit
  docs-only encima de una rama de código **sí dispara el workflow** (~6 min).
  No hay forma de colar docs en un PR de código sin gastar otro CI.
- **Revisión `pr-review-expert`** sobre el diff: **0 MUST FIX**
  (comentario en el PR). Verificaciones hecha: coherencia mecánica de las 5
  superficies, `checkout_of` del CLI, y que los SHA-256 pineados son los del
  release (contra tarballs descargados).
- **Ledger**: `metrics/nsh-0.11.1-20261226.jsonl` → **+4** (bump,
  verificación, CI, merge).

### Bug de la protección de main (encontrado con el PR #3, corregido)

La protección pedía el check requerido con contexto **`build`**, pero el job
del workflow es una matrix (`abi: [arm64-v8a]`) y el check se reporta como
**`build (arm64-v8a)`**. GitHub compara el nombre **exacto** → el requerido
nunca se satisface: el PR #3 quedó `BLOCKED` **con el CI en verde** (check
SUCCESS en HEAD, rama al día con main, 0 approvals requeridas, sin code
owners, sin resolución de conversaciones).

- **Causa:** la fila `metodologia-proteccion-main` del ledger de metodología
  registró el contexto mal desde el origen. El PR #2 entró con `--admin`, lo
  que **ocultó** el desajuste hasta ahora.
- **Fix (2026-12-26, con ok del socio):** `PATCH
  branches/main/protection/required_status_checks` →
  `contexts=["build (arm64-v8a)"]`, `strict=true`. El PR #3 pasó de `BLOCKED`
  a **`CLEAN`** sin `--admin`. Ledger: `metodologia-correccion-contexto-check`.
- **Regla para el futuro:** al configurar checks requeridos, copiar el nombre
  **tal como lo emite GitHub** (`gh pr checks <n>`), no el nombre del job en
  el YAML. Un job con matrix lleva el sufijo.

---

## Higiene de la metodología (2026-12-26, **cerrada**)

Tras la revisión externa de la metodología (DeepSeek), cinco frentes:

1. **`TRABAJO.md` partido** — de 1993 a 76 líneas, sin pérdida de contenido
   (las 1682 líneas con contenido del tramo movido verificadas línea a línea
   contra `git show`). La historia vive en `docs/historial/`. Mergeado
   directo a main (`176fc55`, docs-only `[skip ci]`).
2. **`scripts/check-map-paths.py`** — `MAPA.md` pasa de mantenerse por
   disciplina a tener check automático. Probado **en rojo** (2 rutas falsas
   inyectadas → EXIT=1 señalando la línea) antes de confiarse. Va como primer
   paso de `validate-fast.sh` (falla en ms, antes de los ~5 min de
   compilación). PR #4 → merge `4cd5679`, CI de main ✓ `51990933575`.
3. **Criterio de ADR + regla anti-`--admin`** en `AGENTS.md` (`ce66231`).
   ADR solo si la decisión es difícil de revertir; y si se mergea con
   `--admin` dos veces por la misma causa, es un bug del flujo — que es justo
   lo que pasó con el desajuste del check requerido.
4. **`BACKLOG.md`** — deuda conocida **con disparador comprobable** (regla:
   sin disparador no entra). Siembra: B.1 parche IME, B.2 AAB para Play.
5. **`scripts/check-ime-patch.sh`** — el disparador de B.1 hecho ejecutable
   (baja el tarball del tag, aplica el parche en seco, compara con el
   vendoriado; 0=faalta, 2=upstream movió `term/`, 3=no se pudo decidir).
   **Fuera del gate**: necesita red. Probado los tres caminos, el 2 con un
   pristine alterado vía `IME_PRISTINE`. PR #5 → merge `4c91699`, CI de main
   ✓ `52000622957`. De paso: fuera la rama muerta `fix/sccache-download-retries`
   (0 commits propios; el remoto queda solo con `main`).

Además `check-map-paths.py` se generalizó a `MAPA.md` + `AGENTS.md`
(**131 rutas verificadas, 0 faltantes**).

**Reglas que dejó:** la documentación se sostiene con checks, no con
disciplina; y todo check nuevo se prueba en rojo antes de confiarse
(AGENTS.md §Medición). El propio trabajo de este lote lo demuestra: el checker
detectó un `term/` a secas que yo mismo había escrito en MAPA.md.

---

## Histórico

Aquí solo vive **el estado actual y lo en progreso**. El detalle por fases y
los "estado anterior" están archivados: leer este archivo entero costaba
~2000 líneas al arrancar una sesión, y lo que hace falta para orientarse son
las ~60 de arriba.

| Archivo | Qué cubre |
|---|---|
| [`docs/historial/2026-12-24-a-2026-12-26.md`](docs/historial/2026-12-24-a-2026-12-26.md) | nsh 0.10.1→0.11.0→0.11.1, bootstrap de la metodología (PR #2), P1.5.9 (parche IME), higiene de builds |
| [`docs/historial/hasta-2026-12-23.md`](docs/historial/hasta-2026-12-23.md) | P1.5.x (secundarios Qwen), P1.4.x (kill, CPU%, `arpia-inspect`), P1.3, P1.0–P1.2 |

**Regla:** el trabajo nuevo se escribe arriba; **al cerrar una fase, su
sección se mueve al archivo que le corresponde** (o se crea uno por semana si
el ritmo lo pide). Nada se borra: el ledger `metrics/` es la evidencia
primaria, esto es la narrativa.
