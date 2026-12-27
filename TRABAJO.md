# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo), a `proyecto-arpia.txt` (fuente de verdad) y a `FUTURO.md` (futuras implementaciones aún no comprometidas).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## En progreso (2026-12-27): tag `v1.0.0` — `release-checks` destapó smoke obsoleto; rama `fix/smoke-app-test`

- PR #7 (proceso simplificado) **mergeado**: squash `36eec52`; CI PR ✓
  `52047221398` (10m03s), run de main ✓ `52053540126`.
- Tag `v1.0.0` empujado sobre `36eec52`: `build` ✓ pero `release-checks` falló
  en `nsh test` (run `52064135223`): `App.test.tsx` seguía esperando textos del
  spike viejo; la raíz es la WelcomeView. `nsh test` tarda ~16 min en frío.
- Esta rama corrige `App.test.tsx` a los textos actuales, añade
  `cache-on-failure` a `rust-cache` de `release-checks`, la trampa en MAPA §5
  y la fila del ledger.
- **Siguiente paso concreto:** merge squash de este PR → mover el tag `v1.0.0`
  al merge commit (aún no hay Release publicado: borrar y re-crear el tag) →
  run del tag (build + `release-checks`, ~25 min en frío) → verificar GitHub
  Release (`arpia-v1.0.0-arm64-v8a.apk` + `.sha256`) → cierre docs-only.

## Estado actual (2026-12-26): **icono de la app CERRADO** — mergeado a main como `c31a54f` (PR #6, squash), CI de main ✓ `52039746832` (disparó solo), APK **build 4** **aprobado por el socio en tablet**. Antes: nsh 0.11.1 CERRADO (`72b83b2`, PR #3, build 3) y metodología colaborativa ACTIVA (PR #2 `f55fb3b`).

**Cómo cerró el icono:** el pack de CloudIcon dejaba la marca en el 20.7% del lienzo ("chico al lado de las demás apps"); se regeneró foreground y monochrome pegando el dibujo centrado en un lienzo 3936×3936 **sin re-muestrear** (el escalado lo hace NSH con Lanczos3) → radio 28.0% de la zona segura (límite 30.6%, borde duro 33.3%) = 1.35×. Verificado dentro del APK: xxxhdpi 432×432, radio 28.4%.

**Metodología (2026-12-26):** nuevo **ritmo adaptativo por tipo de tarea** en AGENTS.md (T1 docs/assets, T2 código acotado, T3 grande/sensible) + tres reglas de gasto: un número por decisión, no re-derivar conocimiento (se escribe en MAPA.md §5), dos intentos y paro. Motivo: poner el logo costó una sesión entera por re-derivar cómo NSH trata los iconos y por escribir un re-muestreador en Python que no hacía falta. El socio **no descarga el APK**: se encarga él.

**Fricción anotada:** la rama del PR #6 quedó detrás de main (los docs de metodología subieron encima) → `gh pr merge` rechazó y gh 2.45 no tiene `pr update-branch`; se resolvió con merge local + push normal, a costa de un segundo ciclo de CI (~13 min). **Ramas cortas o rebase temprano.**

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
