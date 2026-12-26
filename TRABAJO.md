# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo), a `proyecto-arpia.txt` (fuente de verdad) y a `FUTURO.md` (futuras implementaciones aún no comprometidas).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## Estado actual (2026-12-26): **nsh 0.11.0 → 0.11.1 — PR #3 abierto con CI verde y APK build 3 listo para tablet** (rama `chore/nsh-0.11.1`, commit `178849a`, run 51961142522 ✓ 15m14s, artifact 9,859,796 B). **NO mergeado**: el socio prueba en tablet y dice "mergeale". Fue el **primer PR de código** bajo la metodología → el trigger `pull_request` quedó **validado en vivo** (disparó solo, sin dispatch). Antes: metodología colaborativa ACTIVA (PR #2 `f55fb3b`) y nsh 0.11.0 CERRADO (APK build 2 aceptado).

### nsh 0.11.1 — resultado del PR (2026-12-26)

- **CI**: dos runs en la rama, ambos **success** — `51961142522` (15m14s, el
  del commit de código) y `51964611022` (6m25s, caché caliente, tras el
  commit de docs). El artifact `arpia-apk-arm64-v8a` mide **9,859,796 B** y
  **9,859,793 B** respectivamente: mismo APK salvo 3 B de timestamp.
  **Autoritativo: el del run en el HEAD de la rama** (descargar el más
  reciente del PR). +168 KB vs los 9,691,476 del build 2.
- **Aprendizado de plataforma**: en `pull_request` el `paths-ignore` se
  evalúa sobre el **diff total del PR**, no sobre el push → un commit
  docs-only encima de una rama de código **sí dispara el workflow** (~6 min).
  No hay forma de colar docs en un PR de código sin gastar otro CI.
- **Revisión `pr-review-expert`** sobre el diff: **0 MUST FIX**
  (comentario en el PR). Verificaciones hecha: coherencia mecánica de las 5
  superficies, `checkout_of` del CLI, y que los SHA-256 pineados son los del
  release (contra tarballs descargados).
- **Ledger**: `metrics/nsh-0.11.1-20261226.jsonl` → **+3** (bump,
  verificación, CI).

**Siguiente (lo espera el socio):** side-load del artifact en tablet →
probar **`sh` en el terminal** (el parche IME debe seguir dando `sh` y el
backspace limpia) + comportamiento general; el primer arranque re-descarga
~85 MB del toolchain del guest (el marker de versión cambió, por diseño).
Con el "mergeale": `gh pr merge 3 --squash --delete-branch` y **verificar que
el run de main exista** (dispatch manual si falta — la anomalía del 2026-12-26).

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

## Actualización nsh 0.11.0 → 0.11.1 (2026-12-26, en curso)

Pedido del socio: subir nsh a 0.11.1 y **verificar localmente** que todo
funciona (sin PR ni APK de aceptación en este ciclo).

**Antes de tocar nada (verificado):**
- v0.11.1 existe: tag `9b9260c`, publicada 2026-12-26; release de fixes y
  rendimiento sobre 0.11.0, **"adds no API and removes none: upgrading is a
  version bump"** → el código del app no debería cambiar.
- **El bug IME (P1.5.9) SIGUE sin arreglarse upstream**: `term/mod.rs` es
  byte-idéntico entre el pristino v0.11.0 y v0.11.1 (`diff` vacío) → el
  parche y las deps por path siguen siendo necesarios.
- El parche aplica **limpio** sobre v0.11.1 pristine (2 hunks, offset 1
  línea) y el round-trip produce un archivo **idéntico** al checkout
  parcheado validado antes (marcador `Rewrite vs reset` presente) — la
  lógica 20/0 de `term::tests` sigue siendo evidencia válida.

**Superficies (las 5 + build, movidas juntas):**
- CLI local: `nsh upgrade` → **0.11.1 (9b9260c)** + runtime android.
- Checkout `nsh/` → v0.11.1 + `patches/nsh-ime.patch` aplicado
  (reconstruido desde el tarball del tag; `nsh/crates/nsh-core/Cargo.toml`
  presente = la regla `checkout_of` de `nsh package` se cumple).
- `Cargo.toml`: las 5 deps nsh-* → `0.11.1` (+ comentarios).
- `engine/src/infra/toolchain.rs`: `NSH_CLI_VERSION` 0.11.1, URLs
  v0.11.1 y los SHA-256 **oficiales** de los assets `.sha256` del release —
  **verificados descargando los dos tarballs**: arm64 `e5e0d268…`,
  x86_64 `2458511b…` (coinciden exactos). El marker de versión hace que la
  tablet re-descargue el toolchain del guest sola.
- CI: `NSH_VERSION` + tarball + comentario de revisión (`9b9260c`) en los
  2 jobs → v0.11.1.
- `nsh.json`: `build` 2 → **3** (la tablet ve el APK como actualización).
- Docs vivos: `AGENTS.md` y `MAPA.md` → v0.11.1 (`9b9260c`).

**Verificación (todo verde, ledger `metrics/nsh-0.11.1-20261226.jsonl`):**
- `scripts/validate-fast.sh`: **EXIT=0** — fmt con `-p` ✓, clippy
  `-D warnings` **0 warnings**, check `--all-targets` ✓, tests **24 passed /
  0 failed** (2 ignored), snapshots 5 ✓.
- `cargo build --workspace`: **0 errores, 0 warnings, 19m18s** — el código
  del app es API-compatible con 0.11.1, sin cambios (coherente con el
  release: "adds no API and removes none").
- `term::tests` **no re-corridos a propósito**: el módulo `term/` entero es
  byte-idéntico entre v0.11.0 y v0.11.1 y el archivo parcheado quedó
  idéntico al que pasó 20/0 — son los mismos bytes con los mismos vecinos.
- sccache: **caché fría** (0 hits / 115 requests, 0 failures) → el build
  tardó 19m18s frente a los 11m25s del bump 0.11.0 (que tuvo 141 hits).

**Flujo recorrido (AGENTS.md):** rama `chore/nsh-0.11.1` → gates
(`validate-fast.sh` + `cargo build --workspace`) → ledger → gates
`commit-craft` (secret_gate CLEAN + message_linter CLEAN) → push → **PR #3**
con la plantilla → CI `pull_request` → APK artifact. **Pausado aquí a
pedido del socio ("hasta el apk")**: el merge es suyo tras probar en tablet.

## Metodología colaborativa (2026-12-26) — bootstrap

El socio definió el nuevo estilo de trabajo: ágil, ordenado, rápido,
colaborativo — "como trabajaría un equipo de colaboradores", experimento que
será un futuro IDE. Codificado en `AGENTS.md` (metodología para cualquier
agente), `MAPA.md` (grafo del proyecto para navegar sin releer el repo) y
`docs/adr/0001-flujo-git.md`. Skills instalados y auditados:
`git-workflow-and-versioning` (addyosmani, 92K installs; el audit marcó 1
CRITICAL = falso positivo: es consejo de tamaño de PR ~100 líneas) y
`design-system` (nextlevelbuilder, 79K; audit PASS). La normativa de UI sigue
siendo `nsh-design-guides`.

**PR `chore/metodologia-colaborativa` (primera rama bajo el nuevo flujo):**
- `AGENTS.md`: flujo git, gates, ledger, skills por momento, nunca-hacer,
  continuidad de sesión.
- `MAPA.md` v1: topografía (mermaid), mapa de módulos verificado contra los
  doc-comments `//!` reales, tabla "toco X → voy a Y", flujo de datos runtime
  y trampas verificadas.
- `.github/pull_request_template.md`: checklist del PR (gate, ledger, MAPA,
  CI, build, revisión, tablet).
- CI: trigger `pull_request` (APK firmado para probar en tablet pre-merge) +
  `paths-ignore` docs/metrics + `[skip ci]` por condición a nivel de job.
- main protegida (check requerido `build` strict + PR requerido + sin
  force-push; `enforce_admins: false` para la excepción docs-only `[skip ci]`)
  — se activa al mergear este PR. Merge: squash.

**Resultados medibles (ledger `metrics/metodologia-20261226.jsonl`):** +3
(bootstrap con gate verde; main protegida vía API; merge PR #2 `f55fb3b` +
CI del pipeline re-verificado por dispatch). **Observación de plataforma:**
el commit de squash-merge NO disparó el push trigger (0 check-suites en
`f55fb3b`, anomalía en ventana de API inestable — 3 EOF hacia api.github.com)
→ mitigación anotada en AGENTS.md: verificar el run tras cada merge; dispatch
manual si falta.

## Actualización nsh 0.10.1 → 0.11.0 (2026-12-26)

El socio pidió cambiar el estilo de trabajo; primer paso: actualizar nsh a
v0.11.0 (`02c8f4f`, publicada 2026-12-23, 689 cambios desde 0.10.1, enfoque
en menos CPU/RAM — Android: UI thread −11–26 %, fotos 256→148 MB). El
parche IME (P1.5.9) **sigue siendo necesario**: `SinkText::commit()` es
byte-idéntico en 0.11.0 (el bug NO está arreglado upstream).

**Bump (superficies, todas verificadas):**
- CLI local: `nsh upgrade` → 0.11.0 (02c8f4f) + runtime android.
- Checkout `nsh/` → v0.11.0 + `patches/nsh-ime.patch` aplica limpio
  (2 hunks, offset 1 línea; round-trip vs pristine).
- `Cargo.toml`: las 5 deps nsh-* → `0.11.0`.
- `engine/src/infra/toolchain.rs` (CLI del guest): versión + URLs +
  SHA-256 oficiales de los assets `.sha256` del release (arm64
  `c2b75bdb…`, x86_64 `518c8536…`, ambos HTTP 200). El marker de versión
  hace que la tablet re-descargue el toolchain del guest sola.
- CI: `NSH_VERSION` + tarball en los 2 jobs → v0.11.0.
- `nsh.json`: build 1→2 — la tablet ve el APK como actualización (el
  anterior obligó a reinstalar a mano).

**Verificación (todo verde, ledger `metrics/nsh-0.11.0-20261226.jsonl`):**
- `cargo build --workspace`: **0 errores, 11m25s** — el código del app es
  API-compatible con 0.11.0, sin cambios.
- `term::tests` sobre el checkout parcheado: **20/0** (el parche conserva
  el comportamiento aceptado en tablet).
- `scripts/validate-fast.sh`: **EXIT=0** (fmt -p + clippy -D warnings +
  check + tests core/engine + snapshots).
- sccache: 141 hits / 485 requests — el cache por contenido absorbió el
  grafo nuevo.

**Cerrado:** CI ✓ run 51874170512, APK 9,691,476 B (build 2) —
**aceptado en tablet por el socio (2026-12-26): "ya probe el apk y esta
bien"**; el build 2 se instaló como actualización limpia (sin reinstall a
mano, como se buscaba). El nuevo estilo de trabajo: awaits socio.

### P1.5.9 — bug IME del terminal ("sh"→"shSh", backspace muerto) — parche al checkout `nsh/` (RECUPERADO + rediseñado)

- **Reportado por el socio (2026-12-24 21:20)**: al anotar `sh` en el
  terminal de Arpía, el IME de Android lo reescribe a `Sh` y la línea queda
  `shSh`; el backspace deja de limpiar.
- **Causa**: `SinkText::commit()` de nsh-base 0.10.1 (`src/term/mod.rs`)
  añade el texto entero cuando el input oculto no coincide con lo ya enviado.
  El IME latino no dispara eventos de composición (`send_composing(true)`
  tampoco ayuda — verificado), así que la reescritura llega por `commit()`
  como append → `shSh`, y el tracking del input oculto diverge de la línea
  real (backspace muerto).
- **Parche** (único cambio, `commit()`): misma longitud o prefijo compartido
  ≥ 1 carácter → reescritura del IME: borrar la cola que no se conserva +
  escribir la nueva (semántica `rewrite` que upstream ya usa en el path
  live); compartido 0 con longitud distinta → append clásico (reset de
  plataforma, comportamiento upstream intacto).
- **Mecánica (v1 — vendor, FALLÓ en CI)**: `[patch.crates-io]` +
  `vendor/nsh-base` (commit `1e66817`). CI run 51849395014 falló en
  `nsh package`: *"nsh-app-arpia depends on nsh-base at
  …/vendor/nsh-base, which is in no nsh checkout"* — el CLI de nsh
  (nsh-cli `crates.rs:checkout_of`, leído del fuente upstream v0.10.1)
  exige que TODA dep nsh-* con path esté dentro de un "checkout"
  (cualquier directorio con `crates/nsh-core/Cargo.toml` en los
  ancestros) y fuente única (mezclar path+registry para el mismo grafo
  nsh-* detiene el comando).
- **Mecánica (v2 — checkout real, vigente)**: las 5 deps nsh-* del app
  (`nsh-core`, `nsh-base`, `nsh-platform-{linux,macos,windows}`) van
  **por path** a `nsh/` — checkout de longbridge/nsh **v0.10.1**, que es
  exactamente la revisión `b799cb0` con la que compila el CLI 0.10.1
  (verificado: `git rev-parse` del tag). `nsh/` va gitignored (no se
  commitea); el parche vive en `patches/nsh-ime.patch` (45 líneas, solo
  `nsh-base/src/term/mod.rs` `commit()` + docs con marcador
  `[Arpía patch]`) y lo aplica CI con tarball del tag + `patch -p1`
  (paso "Fetch nsh checkout + apply Arpía patch" en `build` y
  `release-checks`, con `grep "Rewrite vs reset"` de verificación).
  **Round-trip verificado**: el parche aplica limpio sobre v0.10.1
  pristine y produce exactamente el archivo vendorizado que pasó
  tests 20/0 + gate v1. Resolución validada localmente (réplica de
  `checkout_of` sobre `cargo metadata --no-deps`: las 5 deps → checkout
  único `nsh/` ✓). `exclude = ["nsh"]` (fuera del workspace: no se
  lintea con validate-fast ni hereda perfiles). Al publiquar
  longbridge/nsh el arreglo: quitar el parche, las deps por path y el
  paso de CI; volver a deps de registry.
- **Validación**: simulación de la regla **7/7 PASO**
  (`/tmp/sinktext-sim/sim2.rs`); tests del crate `term::tests` **20/0**
  (re-verificado 2026-12-25, `CARGO_TARGET_DIR=/tmp/nshb-target`, debug=1);
  upstream 0.11.0 **no** lo arregla (diff `term/` solo scroll/untracked,
  verificado 2026-12-24) → el vendor se mantiene hasta que longbridge/nsh
  publique el arreglo (entonces: quitar patch + vendor + exclude y subir
  versión).
- **Gate workspace (validate-fast)**: v2c **✓ superado 2026-12-25**
  (EXIT=0: fmt con `-p` explícito + clippy `-D warnings` + check +
  tests). Hallazgo: `cargo fmt --all` desciende a las deps path de
  `nsh/` (upstream va formateado con nightly rustfmt y el estable lo
  marca) → el gate ahora usa `-p` explícito (app+core+engine+agent).
  sccache absorbió registry→path (solo 10 compilaciones: nsh-base
  parcheado + app). `Cargo.lock`: las 5 deps nsh-* pasan de registry a
  `path = nsh/crates/*`.
- **CI + APK (v2)**: commit `65fc5f8`, run **51855501962 ✓ success**
  (2026-12-25) — el paso "Fetch nsh checkout + apply Arpía patch"
  (tarball v0.10.1 + `patch -p1` + grep del marcador) pasó y
  `nsh package` aceptó las deps por path al checkout. Artifact
  `arpia-apk-arm64-v8a`: **9,444,283 bytes**.
- **ACEPTADO en tablet (2026-12-25)**: socio instaló el artifact y
  anotó `sh` → quedó `sh` y el backspace limpia ("si sirvió").
  **P1.5.9 CERRADO.** Nota de instalación: la primera vez el fix no
  se reflejó; al reinstalar sí — si un APK nuevo no muestra el cambio
  en tablet, reinstalar antes de reportar fallo.
- **Nota de recuperación**: el trabajo se hizo el 2026-12-24 21:20–22:29 y la
  sesión lo perdió cuando jcode se cerró a mitad; el handoff no lo incluyó.
  Recuperado el 2026-12-25 desde el log de sesión + memoria
  `arpia-nsh-vendor.md` + artefactos en `/tmp`. Lección: los handoffs deben
  declarar el trabajo sin commitear.

### Higiene y almacenamiento (2026-12-24)

- **Limpieza**: `target/` había crecido a **41 GB** (repo 43 GB → **43 MB**;
  volumen 93 % → 55 %, 50G libres). `.git` sano (13M — sin inflar). Ledger,
  fuentes y assets intactos (`git status` limpio: `target/` es gitignored).
- **sccache 0.23.0** (binario oficial aarch64-musl, sha256 verificado contra
  el digest de GitHub) en `/usr/local/bin/sccache` + **config global**
  `/home/jcode/.cargo/config.toml` (`CARGO_HOME` compartido con jcode):
  `rustc-wrapper` + `jobs = 4` (RAM: si el LMK mata jcode, se va la sesión
  del agente — ver memoria arpia-ram-pressure).
- **`Cargo.toml`**: `[profile.dev] debug = 1` (solo line tables — el DWARF
  completo era el mayor consumidor; backtraces de pánico siguen útiles;
  **perfil release (APK de CI) sin tocar**). Commit `f6c5eeb` **local, sin
  pushear** (no cambia el APK; viaja en el próximo push).
- **Medido (build frío real, caché vacía)**: `target/` 41 GB → **3.2 GB
  (−92 %)**; nsh-base 5.4G→423M, nsh-app-arpia 3.4G→467M, gtk4 1.4G→136M;
  sccache cacheó 413 deps en **396 MB** (tope por defecto 10G). Regla nueva:
  `rm -rf target` ahora es **barato** — las deps pegan en caché; los bins y
  el link NO se cachean (limitación de sccache con el linker — ahí se va el
  tiempo restante). Stats: `sccache -s`.
- Memorias: nueva `arpia-build-hygiene.md` (qué cachea, topes, trampas) y
  `arpia-ram-pressure.md` actualizada (jobs=4 ya global, no hace falta
  prefijar `CARGO_BUILD_JOBS`).

### P1.5.x — ACEPTADO en tablet (2026-12-24)

- `c49b977` pusheado: CI **✓** (run 51493627397, 11m46s), artifact
  `arpia-apk-arm64-v8a`. **Aceptado por el socio**: "el p1.5 ya esta
  probado, muy bien, se siente mucho mas rapida".
- La sensación de velocidad es coherente con **P1.5.1** (conflation: la UI
  ya no procesa backlog de deltas viejos — siempre trabaja con el snapshot
  más fresco) + resync de protocolo (el daemon ya no queda mudo tras un
  frame malo). Percepción del usuario = evidencia real del fix.
- **Cerrado (2026-12-25, headless)**: `cpu-burn` con el binario actual →
  `max_cpu=101.3%`, 9 muestras, [OK] (umbral >50 %); ledger
  `metrics/P1.4.6-cpuburn-2026-12-25.jsonl`. El asset del APK aceptado fue
  verificado con las strings exactas del fuente (`stdout_truncated`,
  "sigue vivo tras SIGKILL") — contiene P1.4.5+P1.4.6+P1.5. No hace falta
  test en tablet.
- Siguiente frente: P1.4.3 (telemetría de memoria del guest) o lo que
  pida el socio.

---

## Estado anterior (2026-12-23): P1.5.x — lote completo de secundarios Qwen (8 fixes), 3 labs rojo/verde, smoke 14/14, validate-fast ✓. Pusheado (`c49b977`); APK pendiente de aceptación en tablet

### P1.5 — secundarios de la auditoría Qwen: lote completo con evidencia (+8)

Fuente: backlog §P1.4.6 "Secundarios → backlog P1.5.x". Política igual:
verificar cada uno contra el código, medir rojo antes del fix y verde
después. Ledger: `metrics/P1.5-20261223.jsonl`.

- **P1.5.1 — cola del writer acotada + conflation.** El canal `mpsc`
  ilimitado acumulaba deltas cada ≥300 ms si el client dejaba de leer
  (el "riesgo de descontrol de memoria" de socio): OOM gradual en
  tablet. Fix: `sync_channel(256)` + `publish()` con conflation —
  snapshots y respuestas van por `send` bloqueante (nunca se pierden);
  los deltas periódicos por `try_send` (cola llena = se descartan, el
  próximo tick llega más fresco).
  - **Lab nuevo `queue-lab [--secs N]`**: flood con churn (~20
    `sleep 0.5`) mientras el client lee poco; mide frames entregados
    tras drenar + RSS del agente (inicio → pico → drenado).
  - **Trampa de medición descubierta**: el primer par de corridas
    (`--secs 200`) salió INCONCLUSO — el pipeline completo (cola 256 +
    canal del lab 256 + pipe ~290 frames al delta observado ≈ 227 B)
    absorbe ~800 frames ≈ los 666 ticks de 200 s: la conflation nunca
    se ejerció y ambos agentes entregaron ~800. Además el drenaje
    añade ticks (el agente sigue muestreando hasta shutdown). El
    veredicto ahora es de ticks: el flood necesita >900 ticks
    (`--secs 300`) para ser concluyente; pre-fix entrega ~ticks
    (crece con `--secs`), post-fix satura en la capacidad del pipeline.
  - ROJO (agente viejo, `--secs 300`): **1060 frames** entregados
    (801@200s → 1060@300s — crece con el flood, ≈ ticks) y RSS
    912→2808 kB (+1.9 MB: la cola ilimitada retiene los deltas).
  - VERDE (agente nuevo, `--secs 300`): **799 frames** — saturados en
    la capacidad del pipeline e **idénticos al run de 200 s** (799):
    la conflation descartó ~200 deltas y la RSS quedó 12→796 kB.
    Nota de honestidad: el veredicto de estas dos corridas salió con
    la fórmula vieja (bound 570) por una carrera de build —un
    `cargo build` pelado no recompila los bins del engine (hace falta
    `--workspace`) y el job corrió el binario previo a la edición—;
    los números crudos son válidos (la edición sólo tocó la fórmula)
    y la corrección quedó como fila `nota-veredicto` en el ledger.
    Sanity del veredicto nuevo: `--secs 30` → INCONCLUSO
    (~100 ticks ≤ 900, "usá --secs ≥ 300") ✓.
  - Dato extra medido: el agente nuevo (static-pie) arranca con
    **12 kB de RSS** (demand paging) vs 916 kB del dinámico viejo — el
    footprint base del daemon casi desaparece; lo que crece bajo flood
    es la muestreación, no la cola.
- **P1.5.2 — cap de headers + resincronización en el núcleo.**
  `read_frame` leía los headers con `read_line` sin tope (una línea de
  100 MB asignaba 100 MB — contradecía la doc del cap de 8 MiB) y tras
  `TooLarge` dejaba el stream desalineado: el `skip_payload` del agente
  caía `n` bytes desde una posición equivocada (headers restantes +
  `\r\n`), así que el siguiente frame se leía basura y el daemon
  quedaba funcionalmente muerto. Fix: líneas de header acotadas a
  8 KiB + `resync_after_oversize` (consume el resto de headers con
  presupuesto de 64 KiB y el payload anunciado en chunks de 64 KiB —
  nunca asigna lo anunciado); el `skip_payload` del agente sobra y se
  borró.
  - **Lab nuevo `proto-lab`**: ping → frame oversized (`Content-Length`
    = cap+1 con payload exacto) → ping. ROJO (agente viejo): el ping
    final **no obtenía pong** (`pong_c=false`, stream desalineado —
    exactamente el bug predicho). VERDE (agente nuevo): `pong_c=true`,
    el núcleo resincronizó.
- **P1.5.3 — cap de captura en exec.** `read_to_end` sin tope: un
  `cat` de un log grande producía un frame mayor al cap de 8 MiB que
  mataba el stream (el motor respanicneaba el daemon). Fix:
  `MAX_CAPTURE` 512 KiB por stream (el peor caso de escapeo JSON
  mantiene el frame bajo el cap); los bytes más allá del tope se LEEN
  y se descartan (el child nunca se bloquea); flag
  `stdout_truncated`/`stderr_truncated` en el `ExecResult` (serde
  opcional — clientes viejos no se rompen).
  - **exec-lab extendido** con caso cap (`head -c 12000000
    /dev/urandom`). ROJO (agente viejo): el agente generó un frame de
    **28.4 MB** (escapeo JSON ×2.4 sobre bytes aleatorios) — el reader
    murió con `TooLarge` y el stream terminó. VERDE (agente nuevo):
    stdout topado a 496,639 chars con `truncated=true` y el frame
    sobrevivió el wire.
- **P1.5.4 — timeouts ureq reales.** `ureq::get()` usaba la config por
  defecto **sin ningún timeout**: un servidor estancado (WiFi inestable)
  colgaba "Preparar entorno" indefinidamente, sin error ni retry. Fix:
  `download_agent()` con timeout por etapa (DNS 10 s, conexión 10 s,
  envío 15 s, lectura 30 s) — sin timeout global: una descarga
  legítima de ~30 MiB en enlace lento tarda minutos; lo acotado es cada
  **estancamiento**.
- **P1.5.5 — marker de rootfs validado.** El fast path solo miraba
  `bin/bash`: una extracción interrumpida (batería/LMK a mitad) dejaba
  un rootfs corrupto reportado "listo" **para siempre**. Fix:
  `ready_marker_valid()` exige versión + arch + SHA-256 de esta build;
  sin marker válido se re-extrae (el unpack sobreescribe y el marker se
  reescribe al final). Test del fake rootfs actualizado.
- **P1.5.6 — `safe_join` anti tar-slip.** `tar::Archive::unpack` no
  previene escrituras fuera de `dst` (documentado en tar 0.4.47); la
  única barrera era el SHA-256 pineado del tarball. Fix: validación de
  componentes en cada entrada y hardlink (nada de `..`, raíces ni
  rutas absolutas). Riesgo residual documentado en el código: symlink
  comprometido seguido de escritura a través de él (requeriría un
  tarball de Canonical comprometido).
- **P1.5.7 — `current_dir` bomba de tiempo eliminado.** Los adapters
  uProot fijaban el cwd del proceso **host** con una ruta que hoy pasa
  1:1 pero que un caller podría pasar como ruta guest (`/workspace` →
  ENOENT en el spawn host). uProot no hereda el cwd host (el cwd del
  guest viaja en `--workdir` dentro de argv): el `current_dir` era
  redundante y peligroso. Borrado de ambos adapters; `process.rs`
  (host puro) lo conserva — ahí el cwd sí es host y legítimo.
- **P1.5.8 — menores.** `PREPARE_IN_FLIGHT` con guard RAII: un pánico
  en `prepare()` dejaba el flag en `true` para siempre (todos los
  clicks siguientes reportaban "preparación ya en curso" hasta reiniciar
  la app). Guard `STARTED` atómico en `bridge::start`: un segundo
  `start` creaba un canal huérfano y un drainer zombie (un
  `set_interval` de 150 ms drenando un canal que nadie escribía, para
  siempre) — ahora el primer `start` gana y los siguientes son no-ops.
  `agent/Cargo.toml` decía "musl" y el asset real es glibc static-pie —
  docs alineadas con `build-agent-asset.sh`.

Gates: `cargo fmt` ✓, validate-fast ✓ (incluye el test del marker y
clippy con let-chains), smoke **14/14** (nuevo `proto-lab`; `exec-lab`
cubre ahora timeout + cap). Asset del agente regenerado y verificado
(hash idéntico antes/después del rebuild — estaba fresco; static-pie
NEEDED=0 ✓).

Pendiente: push + CI + APK para aceptación en tablet; confirmar CPU%
con quemador en tablet (heredado de P1.4.6).

---

## Estado anterior (2026-12-22): ✕ CERRADO en tablet + APK de P1.4.6 ACEPTADO ("funciona el apk", run 51007056034). Falta confirmar el CPU% con quemador (~100 %). Siguiente frente: P1.5.x (secundarios Qwen) o P1.4.3 (telemetría de memoria del guest)

### P1.4.6 — triage de auditoría externa (Qwen): CPU% off-by-one + timeout que no mataba el grupo (+1)

Fuente: auditoría pegada por socio (Qwen, sobre el repo @ `4136fc1`): 3
"fallos" + ~10 secundarios. Política: **verificar cada uno contra el
código y medir antes de arreglar** — no "arreglar" desde la revisión.

Veredictos:

- **Fallo 2 (guardia de escalada `15 < 9`): YA ESTABA FIXEADO** — es
  P1.4.5 (commit `1200e48`, pusheado). La auditoría es previa al fix; su
  escenario "stubborn" propuesto converge con `kill-lab stopped`
  (smoke 11/11 desde P1.4.5). Sin acción.
- **Fallo 1 (off-by-one en `agent/src/procfs.rs`): CONFIRMADO con
  medición.** El parser consumía el estado (token 0) y saltaba 11
  tokens → leía `stime+cutime` como `utime+stime`. Mapeo empírico de
  `/proc/<pid>/stat` con quemador puro: token11=utime, token12=stime,
  token13=cutime. El reader propio de `arpia-inspect` (`read_proc_stat`,
  `rest.get(11/12)`) ya era correcto — el bug era solo del agente.
  - **Trampa de medición descubierta**: `yes >/dev/null` NO sirve de
    quemador — quema **system-time** (syscalls de write) y el lector
    roto aún reportaba ~81 % (enmascaraba el bug; primero me engañó un
    `&` de bash que medía el subshell wrapper, no al quemador). El
    perfil correcto es **user-mode puro** (`sh -c 'while :; do :; done'`,
    como rustc/cargo en tablet): ROJO = **0.0 %** (lector roto),
    VERDE = **102.6 %** en 9 muestras (lector corregido).
  - Fix: `for _ in 0..11` → `for _ in 0..10` + rationale en el código.
- **Fallo 3 (el timeout de `exec` mataba solo al hijo directo):
  CONFIRMADO con repro.** Escenario nuevo `exec-lab`
  (`sh -c 'sleep 8 & wait'`, timeout 800 ms): ROJO = el `ExecResult`
  llegaba a los **8080 ms** (los nietos heredan los pipes y
  `read_to_end` bloquea hasta EOF); VERDE = **820 ms**, `killed=true`.
  Fix: `process_group(0)` + `kill(-pgid, SIGKILL)` al vencer.
  Limitación conocida: un nieto con `setsid` escapa al grupo → join de
  drains con deadline + salida parcial queda como backlog.
- **Secundarios → backlog P1.5.x** (no atacados este ciclo, sin
  aprobación): marker de distro escrito pero nunca leído (rootfs
  corrupto queda "listo" para siempre); fetch ureq sin timeout de
  cuerpo; riesgo tar-slip en `extract_tar_gz` (mitigado por SHA-256
  pineado); canal mpsc ilimitado hacia el writer del agente; headers de
  `read_frame` sin cap en core; stdout de exec sin cap vs el frame cap
  de 8 MiB; `current_dir` con rutas guest en `container.rs`; docs "musl"
  vs asset glibc static-pie; `PREPARE_IN_FLIGHT` sin RAII;
  `bridge::start` duplicado.

Cambios: `agent/src/procfs.rs` (`0..10`), `agent/src/exec.rs` (grupo +
rationale), **asset del agente regenerado** (la trampa de 4a),
`arpia-inspect` + escenarios `cpu-burn` y `exec-lab` (smoke ahora
**13/13**), ledger `metrics/P1.4.6-20261222.jsonl` (cpu-burn, exec-lab,
sim). fmt, validate-fast ✓.

Re-test del ✕ en tablet: **VERIFICADO (2026-12-22, socio, con el APK del
run 50981856520)** — la app marca `killed` y el proceso desaparece de la
lista. Rama 1 del árbol de decisión de P1.4.5: frente de kill
**CERRADO**; el kill desde el host (P1.4.7) ya no hace falta.

### P1.4.5 — la guardia de escalada estaba invertida: "alive en 313 ms" de tablet queda explicado (+1)

Dato de tablet (`last_kill` haciendo su trabajo): sesión de terminal
nueva → ✕ dos veces sobre el bash → **"kill 11982: alive en 313 ms"**
y la fila no desaparece.

Diagnóstico (headless, lectura de `kill.rs` + medición):

- Los 313 ms coinciden con **un solo** presupuesto de observación
  (300 ms): la guardia `Observed::Alive if sig < SIGKILL` compara
  SIGTERM(15) < SIGKILL(9) = **falsa** → la escalada a SIGKILL **nunca
  disparaba** y el ack caía en "alive … sig ya es maxima" (también
  falso: 15 no es máximo).
- `kill(15)` devolvió 0 (precondición del ack `alive`): **uProot es
  inocente a nivel de syscall** — el proceso existe en el espacio de
  PIDs del agente y es señalable (mismo uid). El bash de tablet
  ignoraba o atrapaba SIGTERM (trap del guest o ptrace-stop del
  tracer); SIGKILL lo habría matado — pero nunca se enviaba.
- Por qué smoke no lo catcheó antes: ningún escenario medía la
  escalada (`plain` muere con SIGTERM; `zombie` no escala).

Cambios:

- `agent/src/kill.rs`: guardia `sig < SIGKILL` → **`sig != SIGKILL`**;
  mensaje unificado "sigue vivo tras SIGKILL"; rationale en el código.
- **Asset del agente regenerado** (`scripts/build-agent-asset.sh` — la
  trampa de 4a): sin esto el fix no llega a kill-lab ni a tablet.
- Escenario nuevo **`kill-lab stopped`** (smoke ahora 11): objetivo con
  SIGTERM en SIG_IGN (`bash -c "trap '' TERM; exec sleep 300"` — la
  disposición ignorada sobrevive al `exec`) → exige `state=killed` +
  `kill_ms ≥ 290` (el presupuesto de observación gastado entero). Con
  la guardia vieja el escenario reporta `alive` (FALLO); con el fix,
  `killed` (PASS). Es la regresión exacta del síntoma de tablet.
- Hallazgo medido: un `sleep` SIGSTOPpeado **no** sirve de objetivo —
  la acción por defecto de SIGTERM lo mata igual (state=gone en 56 ms);
  el objetivo real debe IGNORAR la señal.
- Mediciones: `kill-lab stopped [OK] state=killed kill_ms=321`; smoke
  **11/11** (`metrics/P1.4.5-20261222.jsonl`); fmt, build,
  validate-fast ✓.

Árbol de decisión para la próxima tablet (APK con este fix):

- ✕ en bash → `kill N: killed en ~320 ms` y la fila desaparece →
  **cerrado** (uProot inocente; el kill desde el host de DeepSeek no
  hace falta).
- `alive en ~620 ms` (SIGKILL real ya enviado) → el kill desde el host
  pasa a candidado real (P1.4.7).
- `sin permiso` → EPERM/SELinux → igual host-side.

**Resultado (2026-12-22, socio con el APK del run 50981856520): rama 1 —
`killed` y la fila desaparece. Frente de kill CERRADO; el kill desde el
host de DeepSeek no hace falta.**

### P1.4.4e — instrumentación `last_kill` + evaluación de revisión externa (+1)

Revisión externa (traída por el socio, vía DeepSeek) propuso tres
hipótesis sobre "el bash no cierra". Evaluación contra el código real:

- **H1 (uProot intercepta `kill(2)` / el `/proc` virtualizado miente):**
  no refutable headless — el agente corre dentro de uProot en tablet y
  esta VM no puede anidar proot (`kill-lab uproot` es solo tablet). Pero
  es **comprobable** con la instrumentación nueva: ack `killed` + fila
  que queda → `/proc` virtualizado; `alive` → la señal no llegó; "sin
  permiso" → EPERM/credenciales. Se adoptó su sugerencia de ingeniería #1.
- **H2 (desajuste i32/u32 en el botón de dos toques → el kill nunca
  dispara):** **REFUTADO con el código** — `confirm` es
  `Signal<Option<u32>>` y `pid_of()` devuelve `Option<u32>` (el `pid`
  de `ProcessRow` es `u32`); un desajuste ni compilaría (Rust rechaza
  `Option<i32> == Option<u32>`). Y hay evidencia previa de tablet:
  "cuando toqué la segunda vez no desapareció" prueba que el segundo
  toque SÍ mandaba el kill (lo absorbía el zombie). Se rechaza además
  el botón de un toque: aumenta kills accidentales y la premisa es falsa.
- **H3 (EPERM por credenciales virtualizadas):** plausible solo en
  tablet; el ack ya mapea EPERM → "sin permiso para señalar ese
  proceso" y ahora además se ve en `last_kill`. Su prueba (matar un
  proceso lanzado desde la misma sesión) vale como experimento de tablet.
- **SIGKILL directo (#2):** rechazado — el agente ya escala
  SIGTERM→SIGKILL con verificación en `/proc` (4a); saltearlo pierde la
  medición de estado, que es justo el dato que falta.
- **Kill desde el host / mecanismo nativo de uProot (#3):** alternativa
  de diseño válida (candidata P1.4.x) si la instrumentación demuestra
  que uProot rompe la entrega o miente el `/proc`. Pendiente de dato.
- **Test de integración dentro del guest (#5):** ya existe —
  `kill-lab uproot` (agente real dentro de uProot): no anidable en esta
  VM, solo tablet.

Cambio (se adoptó la sugerencia #1):

- **`ProcessTable.last_kill`:** todo resultado de kill (éxito y
  fracaso) escribe una línea legible `"kill {pid}: {state|error} en
  {ms} ms"`; la UI la pinta monospace atenuada bajo el contador y
  persiste hasta el próximo kill. Diagnóstico de tablet sin logs: el
  estado del ack se ve en un segundo.
- **`feed-kill`** verifica la instrumentación: `last_kill` contiene
  `kill {zom_pid}` y `zombie` (`kill_status_ok` entra en `ok` y el
  veredicto).
- Mediciones: `feed-kill [OK] … last_kill="kill 4492: zombie en 1 ms"`;
  smoke **10/10** (`metrics/P1.4.4e-20261222.jsonl`); fmt, build,
  validate-fast ✓.

**Addendum (captura de tablet 2026-12-22, segunda revisión externa):**

Hechos NUEVOS confirmados en tablet (la captura responde parte de las
preguntas abiertas de 4d):

- El feed lee **PIDs del host Android** (namespace compartido, sin
  traducción): filas 6176/6180/6231 `libuproot.so` con hijos 6179 bash
  (4M), 6183 `arpia-agent` (2M), 6233 bash (4M). El misterio
  `libuproot.so` queda resuelto: el agente ve el `/proc` del host.
- La fila **`app_process64 · app` (174M) ES la fila propia inyectada**
  (P1.4.4c funciona en tablet; el exe en Android es `app_process64`).
  Una sola fila `· app` → **no hay doble conteo**: los 174–186 MB son
  reales y ~94 % es el proceso Android (ART/Zygote + buffers gráficos
  + `.so` descomprimidos), no "el código de Arpía". El RSS cuenta
  páginas compartidas por proceso (techo); el PSS real (smaps_rollup)
  sería menor — candidato a telemetría futura, no es bug.
- Los bash con ✕ (6179/6233) **no son pid 1**: el fix 4d no aplica a
  esas filas. Su fracaso de kill es exactamente lo que `last_kill`
  (4e) diagnosticará en el próximo APK: `alive` = la señal no llegó →
  candidado kill desde el host (P1.4.5); `killed` + fila que queda =
  `/proc`/watch mintiendo; "sin permiso" = EPERM/SELinux.
- La hipótesis i32/u32 se repitió: **refutada otra vez** (ambos `u32`;
  no compilaría). Libuproot "0M" = redondeo real (< 1 MiB), no parser.
- Rechazados: update optimista de la fila (esconde el fallo real — el
  ack verificado de 4a es mejor) y un-toque+SIGKILL crudo (premisa
  falsa; la escalada ya manda SIGKILL con verificación).
- Adoptado: **fix de etiqueta** — `self_row()` descarta exe que empiezan
  por `app_process` (no informa nada en Android) → fallback `"arpia"`:
  la fila se ve "arpia · app" como pidió el usuario. Mediciones: build
  ✓, feed-kill ✓ (exe de la VM intacto: `.l2s.…`), validate-fast ✓
  (micro-fix determinista, sin ledger nuevo).

### P1.4.4d — aceptación de tablet: el bash de la sesión no cierra + diagnóstico de los 170 MB (+1)

Síntomas de tablet (aceptación del APK 4a–4c):

- "le doy cerrar al bash que es la sesión de terminal y no pasa nada".
- "la app marca 170 MB de RAM".

Auditoría del código (headless, antes de tocar nada):

- El agente **rechaza** matar el init del guest (pid 1 → `invalid_request`),
  se rechaza a sí mismo, y EPERM mapea a "sin permiso para señalar ese
  proceso". `drain` lleva todo rechazo a `table.error` y la UI lo pinta
  rojo bajo el contador (los deltas NO lo limpian; solo un snapshot
  nuevo — reconnect — lo borra). Es decir: el intento de kill SÍ llegaba
  y SÍ fallaba con un motivo concreto, pero la fila se quedaba igual y
  el error rojo era fácil de pasar por alto → "no pasa nada".
- Diagnóstico: el bash de "la sesión de terminal" es el **init del
  guest (pid 1)** — el agente lo rechaza siempre. Ofrecerle ✕ era un
  control que nunca puede funcionar (mismo principio que zombie/infra).

Fix:

- **`ProcessRow::closable()` excluye pid 1:** la fila del init del
  guest muestra `–` en vez de ✕. La regla sigue siendo única
  (glifo, color y handler la comparten).
- Mediciones: fmt ✓, build ✓, validate-fast ✓, smoke **10/10**
  (`metrics/P1.4.4d-20261222.jsonl`). Esta VM no tiene /proc/1, así
  que el `–` del init es consecuencia determinista de `closable()`
  (igual que el render NSH).

170 MB — análisis (pendiente de dato de tablet):

- El total ahora INCLUYE a Arpía misma (fila inyectada con su RSS
  real): si la app pesa ~100+ MB, el total es VERDAD, no bug. Además
  el ΣRSS de procesos cuenta páginas compartidas una vez por proceso
  (techo, no uso único).
- Doble conteo solo ocurriría si el agente VIERA el proceso de la app
  (fila `com.alfredourq…` + fila inyectada = dos filas `· app`). La
  evidencia original (el feed no mostraba ninguna fila arpia) dice que
  NO lo ve → una sola fila → 170 MB es real.

Preguntas abiertas para la siguiente aceptación de tablet:

1. ¿Cuántas filas `· app` hay y qué RSS muestra la grande? (una +
   ~100 MB = real; dos = bug de doble conteo → dedup en el siguiente
   incremento).
2. ¿Al pulsar ✕ en el bash apareció la línea roja "matar N: …"? ¿Qué
   pid mostraba ese bash? (si era 1 → ya queda `–` con este fix).
3. ¿El pid del bash cambiaba tras matarlo? (si sí → el supervisor
   uProot lo re-spawnea: comportamiento de sesión, no bug).

### P1.4.4c — clasificación: fila propia de Arpía + infra no closable (+1)

Síntomas de tablet que ataca este incremento:

- "no hay un proceso que diga arpía cuánto RAM consume": el agente corre
  dentro del guest y no necesariamente ve el proceso Android de la app.
- "aparecen tres libuproot.so y tampoco cierran": son los supervisores
  uProot — infra de la sesión, matarlos la tumba; antes se ofrecía un ✕
  que no debía ofrecerse.

Cambios:

- **`engine/src/services/proc_feed.rs`:** `RowKind` (`app`/`daemon`/
  `uproot`/`guest`) clasificado por `comm` — mismo vocabulario que el
  `classify` de `arpia-inspect`. `ProcessRow.kind` + `ProcessRow::
  closable()` (solo `Guest` vivos: zombie no se puede matar, y App/
  Daemon/Uproot sacarían la app, tumbarían el feed o la sesión).
  **Fila propia inyectada:** `self_row()` lee `VmRSS` de
  `/proc/self/status` (siempre legible para el propio proceso) con pid
  centinela 0 (el glob de `/proc` nunca lo emite → keys únicas) y nombre
  `current_exe` con fallback `"arpia"`; `upsert_self_row` la inserta o
  refresca en cada snapshot/delta (RSS fresco, lectura barata). Sin
  cambios de protocolo — clasificación 100 % engine-side, retropatible.
- **`src/processes.rs`:** pid 0 se pinta `–`; la fila App lleva sufijo
  `· app`; Daemon/Uproot/muertos con nombre atenuado; `close_button` usa
  `closable()` como regla única (glifo, color y handler) — `–` y no-op
  para zombie, infra y la propia app.
- **`arpia-inspect`:** el ledger de `sim` agrega `kind`/`closable` por
  fila y el impresor columna KIND; `feed-kill` verifica además la fila
  propia (`kind=app`, RSS real > 0, `closable=false`) y suma `self_ok`
  al veredicto.
- **Smoke: 10/10**, ledger `metrics/P1.4.4c-20261222.jsonl`.

Mediciones headless:

- `sim`: 16 filas — pid 0 `kind=app` con RSS real 8.0 MiB (nombre
  `.l2s.arpia_insp…`: el exe de esta VM es el wrapper de jcode; en
  tablet será el exe de la app o el fallback `"arpia"` — la
  identificación la garantiza el sufijo `· app`); `libproot.so` 1831/
  1885 → `uproot`; `arpia-agent` → `daemon`; el resto `guest`.
- `feed-kill [OK]`: `self_ok=true` (`kind=app rss_kb=8572
  closable=false`), `live_removed_ms=240`, zombie `Z`/`is_dead` ✓.
- Divergencia documentada: la propia fila del tool (`arpia-inspect`, pid
  real visible desde el agente) queda `guest` para el engine (su
  `classify` la llama `tool`) — irrelevante en la app, donde ese
  proceso no existe.
- Puertas: fmt ✓, build workspace ✓, validate-fast ✓, smoke 10/10 ✓.
- No medible headless: el render NSH (sufijo, atenuado, `–`) y qué
  devuelve `current_exe` en el proceso Android — aceptación final en
  tablet.

### P1.4.4b — feed/UI: zombie = muerto + la fila se resuelve con el ack (+1)

Síntomas de tablet que ataca este incremento:

- "cierro un bash de 4 MB y no pasa nada, solo se pinta de rojo": el rojo
  era el arm del primer tap; el segundo mandaba SIGTERM, el zombie lo
  absorbía y el feed viejo no hacía NADA con el `ok=true` (`proc_feed.rs`
  `ok => {}`). Ahora el ack del agente (4a) resuelve la fila al instante.
- "necesitamos saber cuánta memoria consumen para ver si resta": el
  contador dice **"N procesos activos · M MB en RAM"** y los zombies
  (estado `Z`) ya no cuentan como activos — al matar, el número baja.
- "cuando toqué la segunda vez no desapareció": mecánica zombie replicada
  y resuelta (kill-lab zombie + feed-kill).

Cambios:

- **`engine/src/services/proc_feed.rs`:** `ProcessRow::is_dead()` (estado
  `Z`: el pid existe en `/proc` esperando al padre, no consume y no se
  puede matar). `drain()` usa `KillOutcome.state`: `gone`/`killed` →
  `remove_row` (la fila desaparece sin esperar al delta — el ✕ se siente
  instantáneo); `zombie` → `mark_row_dead` (`Z` inmediato en la mesa; el
  siguiente delta confirma el mismo estado desde `/proc`). `None`/`alive`
  → el delta dice la verdad.
- **`src/processes.rs`:** contador excluye muertos; nombre de fila zombie
  atenuado; ✕ → `–` en zombies (un control que no puede funcionar no se
  ofrece — guard doble también en el handler, la fila puede volverse `Z`
  entre el arm y el segundo tap).
- **`arpia-inspect feed-kill` (nuevo escenario):** el `ProcFeed` REAL de
  la app sobre `HostDirectExec`, con un hijo vivo (`sleep 300`) y un
  zombie real (`sh -c 'exit 0'` sin reapientar). Mide: fila viva removida
  tras `feed.kill`, zombie en `Z`/`is_dead`/excluido del predicado del
  contador, mesa sin errores. La herramienta reapienta ambos hijos al
  final (no deja zombies propios).
- **Smoke: 10 escenarios 10/10** (se agregó `feed-kill`), ledger
  `metrics/P1.4.4b-20261222.jsonl`.

Mediciones headless:

- `feed-kill [OK]`: `live_removed_ms=240`, `zombie_state=Z is_dead=true`,
  mesa sin errores — la lógica EXACTA que corre el panel, medida.
- Lo único no medible headless aquí es el render NSH (atenuado y `–`):
  consecuencia determinista de `is_dead()`; la tablet es aceptación final.
- Puertas: fmt ✓, build workspace ✓, validate-fast ✓, smoke 10/10 ✓.

Sigue: **4c — HECHO** (sección arriba: `RowKind` + fila propia con RSS
real + infra no closable) → ahora UN APK de aceptación: los tres
síntomas originales (bash de 4 MB cierra y el contador baja; ✕ no oferta
en `libuproot.so`; fila "arpía" con su RAM) se verifican en tablet.

### P1.4.4a — kill verificado en el agente + puerta de regresión (+1)

Diagnóstico de código de los tres síntomas en tablet (misma causa raíz + dos
decisiones de diseño):

- `agent/src/kill.rs` era un `libc::kill` crudo: el ack `ok=true` solo
  significaba "señal entregada". Un zombie absorbe SIGTERM (kill(2) devuelve
  0) → éxito falso, y la fila persistía porque `procfs.rs` solo remueve pids
  que desaparecen de `/proc` (el zombie espera al padre — el supervisor
  uProot — que no reapienta).
- Los supervisores uProot (`libproot.so`) no son matables por diseño (pid 1
  protegido; matar el tracer tumba la sesión y el feed la reespaune) pero la
  UI los ofrecía como matables.
- Arpía misma está en la tabla pero sin etiqueta (nombre genérico del
  proceso): el usuario no puede encontrar su RAM.

Fix 4a (este incremento):

- **Protocolo:** `proc/kill_ack` gana `state` opcional
  (`gone`|`killed`|`zombie`|`alive`) con `serde(default)` — compatible
  hacia atrás en las dos direcciones (clientes viejos ignoran el campo).
- **`agent/src/kill.rs`:** lee el estado ANTES de señalar (distingue "ya era
  zombie" de "estaba vivo y murió con la señal"); tras SIGTERM observa
  `/proc` hasta 300 ms (muestreo 25 ms); si sigue vivo escala a SIGKILL y
  observa otros 300 ms. El zombie nunca escala (ignora todo): se declara
  `state=zombie` — el dato que la UI necesita para tratar la fila como
  muerta aunque persista en `/proc`. Riesgo residual documentado en el
  módulo: pid reutilizado dentro de la ventana (acotada a 300 ms).
- **`scripts/build-agent-asset.sh` (nuevo):** receta reproducible del asset
  static-pie (`+crt-static`, NEEDED=0, stripped, 1.6 MB). Hallazgo del
  propio ejercicio: **sin regenerar el asset, los cambios de `agent/` no
  llegan ni al tool ni a la tablet** (kill-lab corría el agente embebido
  viejo). Además `daemon_kill` del lab reconstruía el ack JSON a mano y
  tiraba `state` (bug del tool, corregido: el agente sí lo enviaba).
- **Smoke:** `kill-lab-plain` ahora exige `state=gone` y se agrega
  **`kill-lab-zombie`** como puerta de regresión (`state=zombie` +
  `gone=false`): la suite pasa a **9 escenarios, 9/9** (~12 s), ledger
  `metrics/P1.4.4-20261222.jsonl`.

Mediciones headless (kill-lab, agente real aarch64 host-direct):

- plain: `ack_ok=true state=gone`, muerte a **52 ms**.
- zombie: `ack_ok=true state=zombie`, `gone=false` a **3032 ms**,
  `reaped_after_parent_death=true` → REPLICA+ACK: la mecánica detrás del
  "bash que no muere" ahora la DECLARA el agente y es medible.
- Puertas: build workspace ✓, fmt ✓, validate-fast ✓, smoke 9/9 ✓.

Siguieron después: **4b** (hecho — ver sección arriba) y **4c** (etiqueta
"arpia (app)" + su RSS real en el pid propio; supervisores = infra con ✕
deshabilitado). Después, UN APK de aceptación.

### Espejo tablet REFUTADO — Android aísla /proc por uid (2026-12-22)

La premisa aprobada ("la tablet es el mismo dispositivo → el /proc del
host espeja 1:1 los procesos de la app") es **falsa a nivel de aislamiento**.
Evidencia medida con `arpia-inspect` (app abierta en la tablet):

- `sim` contra el baseline previo (`diff` de fase 3): **cero filas nuevas**
  — la app no es visible desde aquí. Ledger: `metrics/P1.4.1-espejo-20261222.jsonl`.
- El shell de jcode enumera **14 pids**; **`/proc/1` no existe**; el padre
  visible (28953) tampoco.
- `id` dice `root` pero `/proc/self/status` dice **`Uid: 10229` real** (uid
  Android de jcode; el root es fachada de proot). Sin `NSpid` ni `uid_map`
  → no hay pid/user namespace: es la **restricción de Android al /proc para
  no-root** (solo se enumeran procesos del mismo uid).
- Los `libproot.so` 1831/1885 y `ante` visibles son la pila de jcode (la
  cadena que corre esta sesión), no la de Arpía.

**Consecuencia:** `sim`/`watch` aquí espejan el host de jcode, no la app. El
experimento espejo no puede darse. P1.4.1 pivota al bucle real del proyecto
(decisión del usuario, 2026-12-22): **diagnóstico y fix headless con
`cargo run`/kill-lab/diff; la tablet solo para la aceptación final del
APK**. El diagnóstico de código del mismo día cerró la causa raíz: ver
P1.4.4a arriba.

### Fase 3 (2026-12-22): `diff` entre corridas del ledger + `scripts/smoke/` versionado

Cierra el trío de tooling aprobado (kill-lab → watch/sim → smoke/diff).
Objetivo: iterar el núcleo con **resultados medibles y comparables** sin
la tablet — correr lo mismo antes/después y leer la diferencia.

**`arpia-inspect diff <old.jsonl> <new.jsonl>`** — compara el último
registro por `cmd` entre dos ledger:

- Escalares de primer nivel que cambiaron (numéricos con tolerancia
  relativa — los % de CPU son floats; bools y strings exactos).
- ΣRSS por clase (`by_class`) en MiB con delta.
- Altas/bajas de filas por **nombre** (multiset): los pids y el cpu%
  cambian entre corridas por diseño — son ruido excluido; el nombre es
  la señal estable. (Verificado: dos `sim` seguidos en ventana estable →
  `identical=true` aunque cambien pids/cpu%.)
- `only_in_old` / `only_in_new` para cmds que existen en un solo ledger;
  `identical` global. `--json` para consumo máquina.

**`scripts/smoke/`** — suite versionada (la "salida esperada" queda en
git, regla no-tests):

- `scenarios.sh`: 8 escenarios con patrones ERE **medidos** de la salida
  real (procs, mem, tree, daemon, sim, watch, kill-lab-plain, diff-self).
- `run.sh`: runner acotado (timeout por escenario), `--jsonl ARCHIVO`
  para ledger de la serie (`{ts_ms, cmd:"smoke", payload:{scenario, pass,
  duration_s, missing_patterns}}`), guard de escenario desconocido, y
  `SMOKE_SCENARIOS` para testear el propio runner. No es parte de
  `validate-fast.sh` (toca al agente real y mata procesos).

**Métricas reales:**

- Suite final: **8/8 pasan en ~10 s** → `metrics/fase3-smoke-20261222.jsonl`
  (8 registros; daemon 2 s, sim 3 s, watch 2 s, kill-lab-plain <1 s).
- `diff` probado en tres formas: self-diff → `identical=true`; cruzado
  (P1.4.1-daemon vs P1.4.2-fase2) → `only in old: daemon / only in new:
  sim watch`; ledger alterado a propósito → `count Δ +1`,
  `total_rss_kb Δ +2048`, `class daemon +0.5 MiB`, `rows -ante x2 -bash x5`.
- Counterexamples del runner (prueba de que detecta regresiones):
  escenario desconocido → **rc=2** con lista de disponibles; patrón roto →
  **rc=1** con el patrón faltante. El test del guard destapó un bug real
  (el guard corría antes del parsing de argumentos — corregido).
- Gate: `validate-fast` verde; clippy catchó un `needless_borrow` en el
  dedup de keys del diff (corregido). El bin tiene 0 warnings.

**Sigue abierto (igual que antes):** P1.4.1 — la confirmación en tablet
(experimento espejo: app abierta mientras corre `sim`/`watch` aquí, mismo
dispositivo) y el escenario `uproot` de kill-lab donde uProot sí executa.
Siguientes de PLAN §12: P1.4.3 telemetría de memoria del guest, P1.4.4
kill endurecido.

### Fase 2 (2026-12-22): `watch` + `sim` + seam de transporte — verificada tras reinicio de jcode

Esta fase la dejó una sesión previa que murió con jcode **sin commitear**
(patón conocido: el IDE se cierra y la sesión se pierde). Se recuperó del
árbol de trabajo, se verificó de punta a punta y se cierra la serie aquí.

**Construido** (550 líneas, 4 archivos):

- `engine/src/infra/pipe.rs`: trait **`DaemonSpawn`** (seam de transporte) +
  **`HostDirectExec`** — spawn del agente directo en el host, sin uProot.
- `engine/src/infra/agent.rs`: `AgentClient::connect` genérico sobre
  `DaemonSpawn` (la app pasa `UprootExecPort`; lo headless, `HostDirectExec`).
- `engine/src/services/proc_feed.rs`: `ProcFeed::start_with_spawn` — el
  servicio REAL de Procesos de la app con transporte propio.
- `engine/src/bin/arpia-inspect.rs`: **`watch`** (espejo streaming: deltas
  del daemon aplicados a una tabla, ~2 Hz en TTY; contadores + ΣRSS por
  clase) y **`sim`** (el ProcFeed real de la app sobre host-direct: las
  filas/contadores exactos que muestra el panel de la tablet, headless).

**Verificación (esta sesión, gates + corridas reales):**

- `cargo check --all-targets` y `scripts/validate-fast.sh` → verdes.
- `sim --wait-ms 3000`: **16 filas, ΣRSS 1023.7 MiB, loaded=true,
  version=5, 5 table changes**; clases: other 1006.5 / uproot 8.0 /
  tool 7.8 / daemon 1.3 MiB. En la tabla: **`arpia-agent` como fila propia
  (daemon, 1.3 MiB)** = consumo propio visible (criterio de P1.4.2), dos
  `libproot.so` y un **bash zombie real (pid 32137, estado Z, RSS "-")** —
  el mismo patrón que el usuario ve en tablet, reproducido en host.
- `watch --wait-ms 3000`: 16 procs, 5 delta frames (+32/-0) en 3 s.
- Ledger de la sesión previa (`metrics/P1.4.2-fase2-20261222.jsonl`):
  `sim` 13 filas loaded=true; `watch` 7 delta frames.

**Qué gana el usuario (la promesa de la fase):** iterar el núcleo de
Procesos/kill en el terminal con las MISMAS filas y contadores que la app,
sin recompilar ni abrir la tablet; y cuando la app corra en este dispositivo
(mismo hardware), `sim`/`watch` espejan 1:1 lo que el usuario toca en UI.

**Sigue abierto:** la confirmación en tablet de P1.4.1 (el experimento del
espejo: usuario abriendo la app mientras corre `sim`/`watch` aquí) y la fase
3 (`scripts/smoke/` versionado + `diff` entre corridas del ledger).

### P1.4.1 (2026-12-22): `kill-lab` + `daemon` host-direct en `arpia-inspect` — MÉTRICAS REALES

Pedido del usuario (aprobado vía AskUser, 3 fases incrementales): potenciar
`arpia-inspect` para iterar en el terminal **sin recompilar la APK** — los
cimientos de la iteración sin GUI ("Arpía IDE"). Dato clave confirmado: **la
tablet es el MISMO dispositivo que esta VM** → el /proc del host espeja 1:1
los procesos de la app cuando corre.

**Construido** (mismo bin `arpia-inspect`, mismos frames que ve la UI):

- `daemon [--wait-ms N]` — sesión **host-direct** con el `arpia-agent` real
  por stdio (protocolo LSP `Content-Length`, sin uProot): `hello_ack`,
  snapshot con RSS/CPU y deltas de una ventana. La stderr del daemon ya NO se
  descarta (cola de 40 líneas): lección P1.4.0, el abort SIGPIPE solo se vio
  reproduciéndolo a mano.
- `kill-lab [plain|zombie|uproot] [--sig N] [--wait-ms N]` — experimentos de
  kill scripteados contra el daemon real, todo al ledger.

**Métricas guardadas** (`metrics/P1.4.1-killlab-20261222.jsonl`,
`metrics/P1.4.1-daemon-20261222.jsonl`):

- `daemon`: agente 0.1.0, rootfs `ubuntu-noble-aarch64`, capacidades
  hello/ping/proc/exec; snapshot 12 procesos, 3 deltas / 18 upserts / 0
  removals en ventana de 2 s.
- `plain` [OK]: `sleep 300` (pid 29924) → visible en el snapshot → SIGTERM
  vía `proc/kill` → ack `ok=true` → muerte en **54 ms** (zombie reapado).
  El camino de kill por protocolo funciona en host.
- `zombie` [OK — **RÉPLICA**]: hijo de python sin reapentar por el padre →
  estado `Z` → `proc/kill` devuelve **ack `ok=true`** (el zombie absorbe la
  señal) → la fila **PERSISTE** (`gone=false` tras 3038 ms) → solo desaparece
  al morir el padre y reapientlo init (`reaped_after_parent_death=true`).
- `uproot` [OMITIDO, acotado]: el tracee nunca aparece en /proc — el proot
  anidado de esta VM no puede ejecutar el binario del guest (mismo bloqueo
  estructural que el abort SIGPIPE de P1.4.0; los binarios dinámicos ni
  siquiera mapean libc). El par supervisor+tracer de uProot sí corre (mismo
  cmdline en los dos); se baja como grupo, cero orphans verificado con `ps`.

**Causa documentada (evidencia de P1.4.1):** el "bash de 4 MB que no muere"
es consistente con la mecánica zombie — la señal se entrega (ack `ok=true`)
pero si el supervisor uProot no hace `wait()` de sus hijos, el zombie queda
en /proc y la fila de la UI persiste para siempre. **Falta confirmar en
tablet** si ahí el supervisor no reapienta o la señal la traga el ptrace: el
escenario `uproot` ya está escrito y acotado para el dispositivo donde uProot
sí puede ejecutar (la tablet).

**Fixes incidentales (la tool misma, con su métrica):**

- La primera versión del escenario uproot **se colgaba**: `read_line` sin
  deadline sobre el pipe de stderr, con el nieto-tracer sosteniendo el extremo
  de escritura. Ahora deadline duro (1500 ms) vía hilo+canal.
- Fuga de orphans: matar solo el hijo directo dejaba el tracer con ppid=1.
  Fix: spawn con `process_group(0)` + `kill_group` (`kill(-pgid, SIGKILL)`) +
  barrido de orphans al inicio (solo cmdline con "uproot"+ruta guest, o
  argv[0] exacto de la ruta guest; nunca el propio pid ni pid 1).
- `proc_state` reutiliza `read_proc_stat` (sin parseo duplicado).

**Gates:** `cargo fmt` + clippy `-D warnings` + `scripts/validate-fast.sh` →
"OK: gate rápido superado"; `all_ok=true` en el ledger; sin orphans tras la
 corrida.

**Sigue (fase 2 aprobada):** `watch` (tabla streaming con deltas) + `sim`
(proyección de las mismas filas/contadores que la app). Con el espejo
mismo-dispositivo: el usuario abre la app Arpía en la tablet mientras corre
`arpia-inspect daemon`/`watch` aquí → capturar las filas reales de la app
(los tres `libproot.so`, el bash de 4 MB) y cerrar P1.4.1 con evidencia
directa. Fase 3: `scripts/smoke/` versionado + `diff` entre corridas del
ledger (regresiones antes de la tablet).

### P1.4.0 (2026-12-21): herramienta de medición `arpia-inspect` — MÉTRICAS REALES

Pedido del usuario tras probar la APK de la tanda 3: el conteo y la RAM
funcionan, pero (a) matar un `bash` de 4 MB no hace nada, (b) aparecen
tres `libuproot.so` que no cierran, (c) no se ve el consumo propio de
Arpía. Decisión: atacar toda debilidad documentándola, con métricas reales
guardadas e iteración desde shell → nace **P1.4 "Núcleo medible"**
(PLAN.md §12): cada resultado medible suma 1 a la serie (P1.4.0, P1.4.1…).

**Construido:** `engine/src/bin/arpia-inspect.rs` (nuevo bin del engine).
CLI headless que reutiliza el stack exacto de la app
(`UprootExecPort` + `PipeSession` + contrato del protocolo):

- `procs` — tabla del host: pid, ppid, name, state, RSS, CPU% (doble
  muestra), `start_time` (anti-TOCTOU futuro), clasificación y cmd.
- `mem` — meminfo + RSS agregado por clase (atribución: uproot/daemon/app/tool/other).
- `tree` — cadenas ppid de los procesos no-`other`.
- `kill <pid> [--sig N] [--wait-ms N]` — señal tipada + verificación de
  muerte sondeando `/proc/<pid>` (detecta zombie: estado `Z`).
- `guest [--work DIR] [--kill PID]` — daemon real bajo uProot: hello_ack,
  snapshot con RSS/CPU, meminfo del guest vía `exec/one_shot`, diff de pids
  host↔guest (¿namespace compartido?) y kill observado por deltas.
- `--json` y `--save ARCHIVO` (ledger JSONL `{ts_ms, cmd, payload}`).

Clasificación heurística (comm/cmdline): `tool` (el propio bin), `daemon`
(arpia-agent), `uproot` (libuproot.so **y libproot.so**), `app`
(com.alfredourq*), `other`.

**Métricas guardadas** (`metrics/`, JSONL):

- `P1.4.0-host-mem-20261221.jsonl`: MemTotal 7 965 884 kB, MemAvailable
  3 582 832 kB; 16 procesos, RSS total 1 073 884 kB (other 1 065 712,
  tool 8 172).
- `P1.4.0-host-procs-20261221.jsonl`: tabla completa con CPU%.
- `P1.4.0-host-tree-20261221.jsonl`: cadenas ppid.
- `P1.4.0-host-kill-20261221.jsonl`: `kill` sobre un `sleep 300` real →
  `delivered=true, gone=true, elapsed_ms=0`; el proceso salió con 143
  (128+SIGTERM). Camino de kill verificado en host.

**Hallazgo clave (misma huella que la tablet):** esta VM ya corre dentro
del proot de jcode y muestra **tres `libproot.so`** (pids 31416, 16870,
29035, todos con ppid 28953 = la app jcode). Es el patrón exacto de los
tres `libuproot.so` de la tablet: cada app lanza ~3 supervisores uProot
(conexión del feed, sesión de terminal PTY y uno más). Salen en la tabla
del guest porque **el guest comparte el namespace de pids del host**
(proot no aísla pids): el daemon ve procesos del lado Android. Matarlos
desde la UI significa matar los propios servicios de la app (feed/
terminal) — por eso "no pasa nada" o se relanzan. Hipótesis para P1.4.1:
el `bash` de 4 MB que no muere es zombie (lo reapienta el supervisor
uProot) o la señal no se entrega a través de la traza de ptrace.

**Intento de guest en esta VM — BLOQUEADO por entorno (documentado):**
el daemon aborta bajo uProot con
`fatal runtime error: assertion failed: signal(libc::SIGPIPE, handler) != libc::SIG_ERR`
(std de Rust al inicializar; el SIGPIPE falla porque esta VM ya está
dentro de un proot → proot anidado). El agente sí corre en el host
(ELF static-pie aarch64, exit 0). La tablet sigue siendo la referencia
para el modo guest; en ella el modo `guest` de la herramienta se podrá
ejercitar cuando el engine sea ejecutable allí (P1.4.6) o vía la propia
UI. Aparte: el drain de stderr de `PipeSession` descarta la stderr del
guest en silencio — P1.4.1 debería exponerla (env var o flag) para
diagnosticar abortos sin reproducir a mano.

**Gates:** `cargo check` ✓, `clippy` 0 warnings ✓, `validate-fast.sh` ✓
("OK: gate rápido superado"). Asset del agente sin cambios (no se tocó
`agent/`), así que no hace falta APK para este incremento.

**Siguiente:** P1.4.1 — diagnóstico de kill con datos (reproducir el caso
bash/zombie y los supervisores; decidir fix: `start_time` en el contrato,
feedback por fila, escalada SIGKILL, limpieza de `confirm`).

### Plan de pulido del núcleo (propuesta 2026-12-21 → formalizada como P1.4 en PLAN.md §12)

Contexto: el usuario quiere pulir el núcleo antes del explorador Files
("files tipo android"), separar la app y hacer toda la lógica predecible
con resultados medibles y chekeables — el experimento que será el futuro
IDE. Análisis feito con skills (adversarial-reviewer + senior-architect
+ barrido manual). Hallazgos y fases:

**Debilidades encontradas (medidas, no impressions):**

1. *Descontrol de memoria — lado guest (el riesgo real):* nada limita a
   los procesos del guest (sin cgroup, sin ulimit/RLIMIT en exec ni PTY).
   Un proceso desbocado se come la RAM de la tablet. El daemon solo
   observa: ni siquiera muestrea `MemAvailable` (proc/watch es solo
   RSS por proceso). `--anti-lmkd` de uProot sacrifica el guest (pospuesto).
2. *Lado app — acotado pero con huecos:* OutputBuffer del terminal
   256 KiB/sesión con gap detection (bien) pero el número de sesiones no
   tiene tope; ProcessTable acotada por pids del guest; canales
   acotados 256 que dropean en silencio (agent events, pipe, bridge);
   FeedCmd unbounded (solo kills, menor); 64 `unwrap/expect` en código de
   producción del engine — un panic en hilo mata el panel en silencio
   (feed muerto = "Cargando…" eterno sin error).
3. *Predictibilidad:* dos vocabularios de evento paralelos — el
   `DomainEvent` de core (casi muerto: solo project.rs + arpia-dev) y el
   flujo real (protocolo agent + BridgeEvent + FeedCmd); P1.3 esquivó el
   diseño de §2 (ports→DomainEvents). Fire-and-forget generalizado
   (kill devuelve (), errores son `String` en una línea compartida,
   last-writer-wins, sin expiración ni códigos). Sin fake del seam del
   agent (existen FakeScaffold/FakePty) — el subsistema más nuevo y
   complejo no tiene seam determinista; verificación = tablet.
   Constantes de timing dispersas (500/250/300 ms, backoff 1→30 s,
   5 s prereq, 256 KiB, canales 256) sin presupuestos declarados.
4. *Medibilidad:* no hay logs estructurados, contadores ni ring buffer
   de eventos; Diagnostics es manual y efímero; los smokes python del
   agente viven en /tmp (no versionados, no comparables entre commits).
5. *Separación:* la orquestación vive en el crate de la app (spike.rs,
   drainers, set_interval) — el engine no es 100 % headless-ejecutable;
   UI y lógica entrelazadas. Tamaños: core 1493, engine 5306, agent
   1059, app 2199 líneas.

**Fases propuestas (cada una verificable):**

- **H0 Observabilidad** (barata, primero): smokes del protocolo del
  agente versionados en `scripts/smoke/` con salidas esperadas (checks,
  no tests — respeta la regla); el daemon muestrea `MemAvailable/
  MemTotal` → indicador de presión de RAM en la UI; ring buffer de
  eventos + contadores en el engine (deltas, kills, reconexiones,
  drops). Empieza a "medir" ya.
- **H1 Núcleo tipado:** vocabulario de evento único (revivir
  DomainEvent v2 o reemplazarlo; jubilar el string-matching de
  BridgeEvent::Line), resultados tipados con código + correlación para
  toda acción, expiración de errores, contención de panics en hilos
  (panic → Died → reconexión, nunca congelación silenciosa).
- **H2 Separación app/engine:** fachada `ArpiaCore` en el engine dueña
  de todo estado e hilos (ProcFeed, TerminalHub, Diagnostics, Prepare,
  futuro FsService) emitiendo un stream de eventos tipado y versionado;
  el crate de la app queda como proyección pura (señales ← eventos,
  cero hilos propios); spike.rs → engine; seam `FakeAgentClient`.
- **H3 Política de memoria** (la respuesta directa al descontrol):
  límites al spawn en el guest (RLIMIT_AS/NPROC vía pre-exec del daemon,
  o cgroup v2 por sesión si uProot lo permite), watermarks de
  MemAvailable → aviso en UI → escalada (matar/colar, con aprobación del
  usuario), tope de sesiones de terminal.
- **H4 Explorador Files** sobre el núcleo endurecido (la meta real):
  servicio fs en engine (notify + gix) con eventos del vocabulario
  único; UI = proyección.

**Decisiones pendientes del usuario:**
1. La regla "sin tests" vs "medible y chekeable": los smokes
   versionados + harness headless la respetan (son checks), pero a
   escala de núcleo quizá valga la pena reconsiderar tests unitarios
   contra fakes — decisión suya.
2. Orden: ¿H0 primero? (además da el indicador de RAM que ya pidió).
3. Dónde vive el plan: TRABAJO.md (propuesta, ahora) → PLAN.md como
   fase nueva (p. ej. P1.4 "Núcleo medible") con aprobación suya.

### Tanda 3 de P1.3b (2026-12-21): fix del segundo toque + contador de procesos

Reporte del usuario con el APK de la tanda 2: "cuando toque la segunda
vez no desapareció" (la fila se arma en rojo "?" pero el segundo toque
no cierra) y pide un indicador de memoria + contador de procesos para
ver si un kill "resta o mantiene igual".

- **Diagnóstico:** la RAM por fila SÍ funciona — el daemon llena
  `mem_rss_kb` (verificado en host: 9/11 procesos con valor;
  `procfs.rs:read_vm_rss_kb` desde `/proc/<pid>/status`). El bug del
  cierre apunta al botón de dos ramas `when/otherwise`: al armar la
  fila nsh reconstruía el elemento y el segundo toque no llegaba a su
  handler. No se pudo reproducir en guest en esta VM (el rootfs de
  jcode rompe el init de std del daemon bajo uProot; en tablet sí
  corre) — el fix va por simplicidad estructural.
- **Fix (`src/processes.rs`, commit `3036090`):** `close_button` es
  ahora **un solo botón estable** por fila — un único `on_press` que
  lee `confirm` en el momento del press y decide armar o matar; el
  look (color, glifo ✕/?) es reactivo sobre la misma señal. Ningún
  rebuild puede comerse el segundo toque.
- **Contador (pedido del usuario):** línea de estado bajo el header:
  `N procesos · X MB en RAM` (recuento vivo + suma de RSS). Al matar
  un proceso la fila desaparece Y el total baja — forma de verificar
  que el kill quedó aplicado.
- Gates: `validate-fast.sh` verde, check Android del app verde (solo
  el warning preexistente `env_logger`). Sin cambios en `agent/` →
  asset NO se regeneró (no hace falta). **Commit local, falta push +
  CI → APK.**

### Tanda 2 de P1.3b (2026-12-21): columna RAM + cerrar proceso

Pedido del usuario tras instalar el APK de la tanda 1 ("funciona lo que
dijiste, sale el % de cpu, pero falta el de ram y la posibilidad de
cerrar"):

- **Contrato:** `proc/kill` nuevo (`ClientMessage::ProcKill { id, pid,
  sig }` + `ServerMessage::ProcKillAck { id, pid, ok, error }`). El
  fallo de kill NO es `error` de protocolo: es `ok: false` con detalle
  (ESRCH es una carrera común, no rotura del canal). Validaciones del
  daemon: `pid > 0`, pid ≠ 1 (init del guest), pid ≠ propio, señal
  1..=64 — esas sí son `error { invalid_request }`.
- **Daemon:** `agent/src/kill.rs` (kill(2) vía libc — única dep nueva,
  syscall puro de Linux; la regla "sin deps de plataforma" sigue viva).
  Síncrono en el loop principal (el syscall no bloquea).
- **Motor:** `AgentClient::proc_kill()` + `KillOutcome`; `ProcKillAck`
  entra en `response_id`. `ProcFeed::kill(pid)` mete el pedido por un
  canal mpsc que el hilo del feed atiende en su drain (nunca bloquea la
  UI); un kill rechazado aparece en la línea de error de la tabla.
- **UI (`src/processes.rs`):** columna **RAM** (RSS en MB, "–" sin
  dato) y botón ✕ por fila con **confirmación de dos toques** (primer
  toque arma la fila con "?"; segundo envía SIGTERM por el feed; armar
  otra fila desarma la anterior). Colores siguiendo `ui/button.rs`
  (destructive sobre background).
- **Smoke de kill en el host** (python, frames reales): kill válido →
  ack ok y la víctima muere con SIGTERM; kill sobre pid muerto →
  `ok: false "el proceso ya no existe"`; pid 1, pid 0 y señal 99 →
  `invalid_request` con su mensaje. Asset aarch64 regenerado (trae
  `proc/kill_ack`).
- **Limitación de exec confirmada con Timing:** un one-shot que deja un
  nieto con el pipe de stdout abierto retrasa el `exec/result` hasta que
  el nieto muere (medido: `duration_ms` 30 s con timeout de 3 s) — es
  la limitación ya anotada en la tanda 1; el arreglo (matar el grupo de
  procesos o no esperar EOF tras kill) sigue pendiente.
- Gates: `validate-fast.sh` verde, check Android de libs verde, asset
  regenerado.

### Falta de P1.3b (después de la tanda 2)

1. Explorador estilo Files (§11.5): FS nativo + notify + gix.
2. Kill de sesión **con árbol** (supervisor de sesiones + `session/kill`;
   el kill por proceso suelto ya existe desde la tanda 2).
3. RAM libre/total real en la vista (mezcla real-vs-fake, D3).
4. (de P1.3a) Toolchain rustup/cargo en el store: el manifest lo declara;
   la instalación real vía rustup dentro del guest falta.
5. (técnico) exec: no esperar EOF de pipes tras matar por timeout /
   matar el grupo de procesos del hijo.

---

## Tanda 1 de P1.3b (2026-12-21): huecos de contrato + `proc_feed` persistente

- **Contrato (huecos 1–4 y 6 resueltos, `core/src/agent.rs`):**
  - `hello` y `hello_ack` llevan `id: Option<u64>` (hueco 2): el cliente
    manda el hello con id 0 (constante, no colisiona con `next_id` que
    arranca en 1) y el handshake correlaciona por id; tolerante con
    daemons viejos que no ecoan.
  - `ServerMessage::Error` lleva `id` (hueco 1): los errores del dispatch
    (`not_implemented` vía `ClientMessage::correlation_id()`, errores de
    exec) entran a la ruta de correlación y resuelven su waiter en vez de
    caer al canal de eventos por timeout.
  - `ServerMessage::ExecResult.killed: bool` (hueco 4): el daemon marca
    `killed: true` cuando el timeout mata al proceso (`code: None`).
  - `proc/delta` **sale de `response_id`** en el dispatcher del motor
    (hueco 3): los deltas siempre son pushes; el id del watch queda solo
    como trazabilidad.
  - Hueco 6 decidido: **la validación de `compatibility_key` vive en el
    cliente** (el daemon anuncia el suyo; el motor compara con el manifest
    del store) — documentado en el campo `hello.compatibility_key`.
  - Hueco 5 (reconexión idempotente): el daemon ya responde a cada `hello`
    (re-hello = re-ack); la sesión reutilizable real queda posposta — el
    respawn crea PipeSession nueva, que es lo que consume `proc_feed`.
- **`engine/src/services/proc_feed.rs` (nuevo):** feed persistente — hilo
  dueño de un `AgentClient` que conecta (config del manifest, mismos
  prerequisitos que Diagnósticos), se suscribe `proc/watch` (500 ms,
  cpu+mem) y aplica snapshot/deltas a una tabla versionada tras `Mutex`.
  Respawn con backoff: muerte o handshake fallido → 1 s ×2 tope 30 s,
  reset tras handshake exitoso; prerequisito faltante (rootfs/manifest/
  binario) reintenta cada 5 s sin tormenta de errores (el boot-run lo
  arregla solo). Los últimos rows quedan visibles mientras reconecta.
- **`services/process.rs` ELIMINADO** (el scrape sed vive en el historial,
  commit anterior a este): `ProcessRow` ahora sale de `ProcessInfo` del
  daemon y trae `cpu_pct` + `mem_rss_kb`.
- **UI (`src/processes.rs`):** consume `ProcFeed` (drainer 500 ms sigue
  igual, compara `version()` y clonea solo en cambio); nueva columna
  **CPU%** (1 decimal, "–" sin muestra aún).
- **Asset del daemon regenerado:** cross-build
  `aarch64-unknown-linux-gnu` static-pie strip (NEEDED=0, 1.5 MB) con los
  cambios de contrato; smoke de round-trip en el host (python, frames
  reales): hello_ack con id, pong, snapshot 11 procesos, delta, exec
  timeout → `killed: true`, `not_implemented` con id, shutdown 0.
- **Limitación hallada en el smoke (posponer):** el `duration_ms` de un
  exec que muere por timeout incluye el drenaje de los pipes hasta EOF —
  si el hijo deja nietos con el pipe abierto, el resultado llega tarde
  (el daemon solo mata al hijo directo). Candidato: matar el grupo de
  procesos (`setsid`/`killpg`) o no esperar EOF tras kill.
- Gates: `validate-fast.sh` verde, check Android de libs verde (solo el
  warning preexistente `UPROOT_BIN`), sin tests nuevos. Wrapper nuevo del
  check Android: `/tmp/ndk-ar.sh` (llvm-ar) — `CC_aarch64_linux_android` +
  `AR_aarch64_linux_android` son las vars que usa cc-rs.

---

## Estado anterior (2026-12-21): P1.3a CERRADA — agente vivo en tablet

Plan aprobado por el usuario (agente + fast-path FS + workspace/store) e
integrado en **PLAN.md §11** con correcciones verificadas contra el código:
fases **P1.3a Cimientos / P1.3b Superficies / P1.3c Avanzado**, decisiones
D1 (agente = asset embebido cross-compilado en CI), D2 (no mover `nsh/`;
`store/` en paralelo), D3 (Recursos mezcla real-vs-fake), D4 (transporte del
agente con evidencia, §11.8.1). El viejo "P1.3 Flujo de creación" queda
renumberado (diferido a Fase 2 "Proyectos").

### Hecho hoy con subagentes (2026-12-21)

- **A (investigación uProot) — RESUELTO: pipes persistentes GO.** uProot 0.3.4
  no toca el stdio del guest (hereda fds; el código TTY es aditivo,
  `main.c:4069-4080`); supervisor subreaper mantiene vivo el árbol
  `app → supervisor → guest` y **reenvía señales** al guest. Kill correcto =
  **SIGTERM al supervisor** (SIGKILL lo dejaría huérfano vivo). No hay
  PDEATHSIG: si la app muere, el agente debe salir en EOF/EPIPE.
  `--anti-lmkd` sacrifica al guest (posponer), `--bg` añade latencia (no para
  daemon RPC), `--kill-on-exit` siempre. qrush-ide no tiene patrón de agente
  (solo one-shot + PTY). Detalle completo y 7 huecos de tablet en PLAN.md
  §11.8.1-8; fuente del repo en `/tmp/uproot-src`.
- **B (código core) — HECHO:** `core/src/path_resolver.rs` (lógico ↔ físico,
  guardián de rutas virtuales `/proc /sys /dev /run`, `WorkDirs` con los
  nombres físicos reales `ubuntu/projects/nsh/bin/store`) y `core/src/store.rs`
  (`StoreManifest` serde con validación, newtype `CompatibilityKey`
  `distro-codename-arch`, `StoreSubdir`, `CacheCategory`, `profile_script()`
  generado del manifest). Deps nuevas en core: serde + serde_json (documentado).
  Gate `validate-fast.sh` verde; 5 tests existentes pasan; sin tests nuevos.

### Hecho (tanda 2, subagentes C y D + contrato propio)

- **Contrato `core/src/agent.rs`** (fuente única, escrito por el orquestador):
  tipos v1 del protocolo (§11.3) + framing LSP (Content-Length, cap 8 MiB,
  tolerante a campos desconocidos, `id` opcional para correlación).
- **C (engine):** `infra/pipe.rs` — `PipeSession`: pipes persistentes sin
  PTY, `--kill-on-exit` siempre en el argv, kill ladder SIGTERM→SIGKILL con
  la evidencia de §11.8.1, reader thread + backpressure (canal 256), stderr
  drenado en hilo propio. `infra/agent.rs` — `AgentClient`: handshake
  hello/hello_ack con timeout (10 s), correlación por id (despachador con
  mapa de pendientes), pushes al canal de eventos, muerte expuesta como
  `AgentEvent::Died` (respawn = seam P1.3b). `argv_with_extra()` nuevo en
  `container.rs`; `libc` pasa a `cfg(unix)` en engine.
- **D (guest):** crate `arpia-agent` funcional: `lib::run<R,W>` genérico
  sobre IO, hilo escritor único (evita deadlock watch↔loop), `proc/watch`
  con snapshot+deltas (acotado ≥300 ms; `cpu_pct` relative-a-un-core,
  USER_HZ=100 documentado), `exec/one_shot` con timeout+kill, identidad
  desde `/etc/os-release`, EOF→exit limpio (§11.8.1). Smoke manual en /tmp
  con round-trip real: hello_ack, ping, exec, timeout, frame corrupto,
  shutdown, EOF, deltas ≥321 ms.
- Gates del orquestador: `validate-fast.sh` verde, check Android
  engine+app verde (solo el warning preexistente `UPROOT_BIN`).

### Huecos de contrato reportados por C y D — RESUELTOS en la tanda 1 de arriba

1. `ServerMessage::Error` sin `id`: los errores no se correlacionan con su
   petición (caen al canal de eventos; el waiter falla por timeout).
2. `hello`/`hello_ack` sin `id`: el handshake vive fuera de la ruta de
   correlación genérica.
3. `ProcDelta` ecoa el `id` del watch: ambiguo snapshot-vs-deltas.
4. `ExecResult.code: None` no distingue señal de timeout (sugerido `killed`).
5. Reconexión idempotente (§11.2: hello con sesión reutilizable) pendiente.
6. El daemon anuncia su propio `compatibility_key`, no ecoa el del client:
   decidir dónde valida el motor.

### Hecho (tanda 3+4: el agente se usa de verdad en la app)

- **Asset del daemon:** `engine/assets/arpia-agent-aarch64` — cross-build
  `aarch64-unknown-linux-gnu` **static-pie** (`+crt-static`, NEEDED=0,
  stripped, 1.5 MB). Motivo gnu-no-musl: sin linker musl en la VM; host y
  guest comparten noble/glibc 2.39 y estático elimina hasta esa dependencia.
  Embebido con `include_bytes!` (patrón UPROOT_BIN) en
  `engine/src/infra/agent_asset.rs`.
- **E (engine):** `infra/store_layout.rs` (mecánica FS del store), Prepare
  extendido **de forma aditiva dentro de Verify**: layout `store/` + 7
  subdirs, `manifest.json` (compatibility_key `ubuntu-noble-aarch64` —
  vocabulario `std::env::consts::ARCH` porque el daemon anuncia eso y el
  handshake lo compara), `<rootfs>/etc/profile.d/arpia.sh` desde
  `profile_script()`, instalación atómica del agente en `<store>/bin/`
  (falla → línea `✗` y prepare termina igual en Ready), binds lógicos
  `<work>/projects:/workspace` + `<work>/store:/opt/arpia` en PTY y
  diagnósticos. `EnvService::store_status()` (FS puro). Servicio
  `services/diagnostics.rs`: `Diagnostics::run_checks() -> Vec<CheckResult>`
  (5 chequeos: store, agent-binary, agent-ping con latencia, proc-snapshot,
  exec-uname; client efímero connect→shutdown; nunca panics).
- **F (UI):** `src/diagnostics.rs` (280 líneas) + rail "Diagnóstico" en
  `panel.rs`: botón "Ejecutar chequeos" (compuerta AntiBool estilo
  PREPARE_IN_FLIGHT), hilo std + drainer 250 ms (puente propio, bridge
  intacto), estado `DiagRun { Idle, Running, Done }`, badges
  Ok/Warn/Fail con componentes de `src/ui/`, línea de contexto StoreStatus,
  resultados en scroll. Terminal y Procesos sin cambios.
- Gates del orquestador en cada tanda: validate-fast + check Android verdes;
  sin tests nuevos; smoke desktop imposible (sin DISPLAY) — el smoke real es
  la tablet.

### Smoke en tablet — ✅ VERIFICADO (2026-12-21, APK del run 50718880089)

El usuario confirma que el APK es **funcional** en tablet: prepare con el
wiring del store y la vista Diagnóstico operan. Queda cerrado el gate
`agent-ping` (static-pie bajo uProot + handshake hello/hello_ack).

Guion que se corrió:

1. Instalar el APK nuevo, abrir Arpía y **Preparar** (el wiring del store
   corre dentro de Verify; si algo falla se ve una línea `✗ store: …` y el
   prepare termina igual en Ready).
2. Rail → **Diagnóstico**: las 3 badges de contexto (store/manifest/agente)
   deberían estar en verde tras el prepare.
3. **"Ejecutar chequeos"** — esperado todo OK: `store` (manifest + subdirs),
   `agent-binary` (755), `agent-ping` (latencia ms — **el gate real**:
   static-pie bajo uProot + handshake hello/hello_ack son surface nueva),
   `proc-snapshot` (N procesos), `exec-uname` (Linux … aarch64).
4. Si `agent-ping` falla: el `detail` trae el mensaje (version_mismatch,
   spawn, EOF…). Primer candidato: exec de static-pie bajo uProot.
5. **Regresión**: Terminal y Procesos deben seguir funcionando (los binds
   lógicos son aditivos pero cambian el set de mounts de las sesiones).

### Siguiente — ver "Falta de P1.3b" al inicio del archivo

**Reglas de trabajo (absolutas):** sin tests nuevos, solo checks (fmt +
clippy `-D warnings` + check host + check Android de libs + gate
`scripts/validate-fast.sh`); TRABAJO.md vivo; **preguntar antes de pushear**
(docs-only → `[skip ci]`, código → CI genera APK de tablet).

---

## Estado anterior (2026-12-20, noche)

**Cerrado hoy:** P1-T.7 (DNS guest, doble fix: resolv.conf real + modo 0644),
P1-T.8 (symlink `nsh` en el guest), P1-T.9 (run de arranque automático —
evidencia en tablet), actualización nsh 0.9.0→0.10.1 + uProot 0.3.2→0.3.4,
definición UI bienvenida+panel, **P1.0.1 theme.json**, **P1.0.3 DESIGN.md**,
**P1.0.2 capa `src/ui/`**, **P1.1 AppStore + bridge** y **P1.2 WelcomeView +
MainPanel** (secciones abajo).

**Push 2026-12-20 (aprobado por el usuario para ver el resultado):**
`54e2d1b..885cced` — lleva a origin/main P1.0.2, P1.1 y P1.2 (8 commits).
**CI success** (run 50692035257, 5m4s): artifact `arpia-apk-arm64-v8a`
(8.5 MB) listo para instalar en tablet. Pendiente de tablet: evidencia
P1.2 (gateo de Iniciar, tira de estado, rail, procesos del guest) +
capturas light/dark; el usuario quiere ver el resultado para dar ideas
nuevas. Seguimiento de CI con `gh`: el PAT de `/root/.git-credentials`
exportado como `GH_TOKEN` funciona (scopes repo/workflow).

**Siguiente orden del plan:**
1. ~~**P1.1** — AppStore + bridge~~ **HECHO**.
2. ~~**P1.2** — WelcomeView + MainPanel~~ **HECHO** (runtime pendiente de
   tablet: navegación, terminal en el panel y lista de procesos contra el
   guest real).
3. **P1.3** — DIFERIDO (sección "Proyectos" en Fase 2). Lo que sigue del
   plan son las tareas de Fase 1 restantes (P1-U.*) y la verificación en
   tablet de todo lo visual de P1.0–P1.2.

**Pendiente visual (tablet):** capturas light/dark del theme (P1.0.1) +
evidencia P1.2 (WelcomeView gateada por el boot-run, rail Terminal/Procesos,
lista de procesos del guest). Esta VM no tiene DISPLAY.

**Nota (preexistente, no bloquea):** en el target Android el check de libs
avisa `UPROOT_BIN is never used` en `engine/src/infra/container.rs` (el
uso vive en caminos `cfg` de desktop). Es previo a P1.2 y el host gate
(clippy `-D warnings`) pasa limpio.

**Reglas de trabajo (absolutas):** sin tests nuevos, solo checks (fmt +
clippy `-D warnings` + check host + check Android de libs:
`cargo check -p arpia-engine -p nsh-app-arpia --lib --target
aarch64-linux-android` con wrappers NDK en /tmp); TRABAJO.md vivo; **preguntar
antes de pushear**.

---

## Hecho (2026-12-20): P1.2 — WelcomeView + MainPanel

La pantalla de la app (PLAN.md P1.2, redefinida con el usuario):
bienvenida en cada arranque con **Iniciar** gateado por el boot-run, y
panel con rail (Terminal, Procesos) + tira de estado.

### Archivos

- **`src/lib.rs`** — enum `Screen { Welcome, Panel }`: la navegación
  bienvenida ↔ panel es la señal `screen` dentro de una sola ventana
  (decisión del usuario; `NavStack` con back del sistema = evolución).
  `App()` crea la señal (un solo dueño, en la raíz) y `when`/`otherwise`
  monta cada vista. La barra de entorno vieja (botones crudos + status)
  se eliminó: vive en la tira del panel con la capa `ui`.
- **`src/welcome.rs`** — identidad (nombre + bajada), 3 propuestas de
  valor (icono `ui` + texto), estado del entorno (dot + etiqueta +
  barra mientras prepara) y el botón en tres ramas de la misma señal:
  `Ready` → **Iniciar** (navega), `Checking`/`Preparing` →
  **Preparando…** deshabilitado (la base rechaza el press — DESIGN.md
  §2), `Failed` → **Reintentar** (re-corre `spike::spawn_prepare()`).
- **`src/panel.rs`** — `main_panel(hub, store)`: tira superior delgada
  (dot + última línea de status + Preparar/Probar `Secondary/Sm` +
  barra del prepare debajo mientras corre) y cuerpo rail + área de
  trabajo. Rail: dos items `Row` (48 pt) `Ghost` con `selected`
  enlazado a la señal (acento de fondo + texto `foreground`/
  `muted_foreground`). Las dos secciones quedan **montadas** y la
  inactiva `hidden()` (display:none — patrón de tabs de las guías):
  `terminal_panel` spawnea su primera sesión al montar y remontarla en
  cada switch spawnaría una por visita; así las sesiones sobreviven.
- **`src/processes.rs`** — feed del guest: hilo de fondo (una sola vez
  por proceso, `OnceLock`) lista cada 3 s vía
  `ProcessService::list()` con compuerta `AtomicBool` (un listing a la
  vez; un guest lento se salta un tick); drenador `set_interval(500 ms)`
  en el hilo del engine proyecta versión/rows/error en señales (patrón
  producer/drainer de P1-T; nada blocking en el hilo del engine). UI:
  carriles fijos PID/Nombre/Estado (PID monoespaciado — números
  alineados), lista virtualizada (`list` + `keys` por pid + `separator`
  hairline + empty), línea de error visible mientras el guest no está
  listo, "Cargando…" hasta el primer listing. Sin refresco manual: el
  timer ya lo hace (un botón que no añade nada sería un handler que no
  hace nada, DESIGN.md §2).
- **`src/ui/status.rs`** (nuevo) — `status_dot(tone, pulsing)`: dot de
  10 pt, color de token con transición `motion-instant`; **respira**
  (pulso de opacidad `Keyframes::Pulse`, `motion-slow` ease-in-out)
  mientras Checking/Preparing; con `reduce_motion()` el pulso descansa.
  `progress_bar(percent)`: track `muted` 4 pt + fill `primary` con
  `scaleX` + `origin_left` (transform, no width), transición
  `motion-base` ease-out; con reduced motion salta al valor.
- **`src/store.rs`** — `env_tone(&EnvState) -> AdaptiveColor`: el
  vocabulario de color del dot (success/warning por nombre — el patrón
  de `badge.rs`; destructive; Checking neutro).
- **`engine/src/services/process.rs`** (nuevo) — `ProcessService` sobre
  `UprootExecPort` (`<work>/ubuntu`): `list()` corre un `sh -c` que lee
  `/proc/<pid>/comm` y el `State:` de `/proc/<pid>/status` con `sed`
  (Ubuntu Base no trae procps ni awk; sin instalar nada), parsea
  `pid|name|state` y ordena por pid (el glob de `/proc` ordena
  léxicamente: 10 antes que 9). `ProcessRow { pid, name, state }`.

### Verificación

- Gate `scripts/validate-fast.sh` **verde** (fmt, clippy `-D warnings`,
  check workspace, tests legos, snapshots).
- Check Android de libs (`cargo check -p arpia-engine -p nsh-app-arpia
  --lib --target aarch64-linux-android`, wrappers NDK) **verde** — con el
  warning preexistente de `UPROOT_BIN` (arriba).
- Cheques headless del plan (tap navega / selección cambia área / fake
  ExecPort) sustituidos por la regla "sin tests" del usuario: las vistas
  consumen el store y el servicio de verdad (compilan y cablean en la
  app real). **Evidencia runtime pendiente de tablet** (es la verificación
  que el plan pedía y esta VM no puede dar: sin DISPLAY).

### Decisiones y desviaciones de DESIGN.md (pasada de pulso pendiente)

- **Cross-fade bienvenida↔panel y entrada de marca/ola de filas**: no
  implementados — `when`/`otherwise` rehace la rama al voltear (swap
  inmediato). El inventario de motion (§3) los pide; quedan para la
  pasada de pulso con verificación en tablet (el sistema de animaciones
  de NSH necesita prueba visual que esta VM no puede dar).
- **Selección deslizante del rail** (DESIGN.md §4 fila 2): v1 marca la
  selección con acento de fondo + texto; el indicador que desliza
  queda para la pasada de pulso.
- **Skeleton del listado de procesos**: v1 muestra "Cargando procesos…"
  (texto) hasta el primer listing; el skeleton pulsante (§3 fila 11)
  queda para la pasada de pulso.
- **Tira de estado: arriba** (decisión del plan "tira superior delgada o
  pie del rail — decidir al implementar"): arriba porque la barra del
  prepare crece sin empujar el rail, y Preparar/Probar quedan junto al
  dot que su estado ilustran.
- `hidden()` (display:none) en vez de desmontar/remontar secciones:
  preserva las sesiones del terminal (spawn-on-mount) y el estado del
  feed de procesos.

---

## Hecho (2026-12-20): P1.1 — AppStore + bridge (commits `37ac06e` + `7c2bbce`)

La columna vertebral reactiva (PLAN.md P1.1): estado estructurado del
entorno + canal engine→UI para que P1.2 (WelcomeView/panel) lea señales.

### Archivos

- **`src/store.rs`** (nuevo) — `AppStore` `Copy`: señales `env`
  (`Signal<EnvState>`, inicial `Checking`) y `status`
  (`Signal<SharedString>`, strip de la última línea). Readers para
  bindings; writers (`set_env`/`push_line`) los llama **solo** el bridge.
  `App()` lo crea y lo provee como contexto (los cuerpos lo leen con
  `use_context` en P1.2).
- **`src/bridge.rs`** (nuevo) — `BridgeEvent::{Env(EnvState), Line(String)}`
  (valores, nunca señales). Canal `std::sync::mpsc::sync_channel(256)`
  (acotado como pide el plan; tokio no cabe en el `Fn` del `set_interval`
  y `Receiver::try_recv(&self)` sí encaja). Sender por-engine en
  `RwLock<Option<SyncSender>>` — lección qrush: un `OnceLock` global
  dejaría publicar al primer engine para siempre. `start(store)` instala
  el sender y spawna el drainer `set_interval(150 ms)` dueño del componente
  raíz (cerrar la app cierra el drainer); coalescea cada tick: el último
  estado y la última línea ganan, ≤1 escritura de señal por tick. Canal
  lleno → drop (el estado coalescea; nada de backpressure, el PTY no pasa
  por aquí).
- **`engine/src/services/env.rs`** — `EnvState`
  (Checking / Preparing{phase, percent} / Ready / Failed{message}) +
  `PreparePhase` (Ubuntu/Nsh/Verify); `prepare_structured(report, state)`
  emite Checking→Preparing{0%}→…→Ready/Failed; `progress_reporter_with`
  cruza los pasos de 5 % por el sink estructurado (clamp a u8 con
  Content-Length mentiroso). `prepare(report)` delega con sink vacío —
  sin ruptura; tests existentes intactos.
- **`src/spike.rs`** — ya no hay `SpikeLog`: `spawn_prepare()`/
  `spawn_probe()` emiten `BridgeEvent` en el canal; compuerta
  `PREPARE_IN_FLIGHT` intacta (P1-T.9).
- **`src/lib.rs`** — `App()` provee el store, arranca el bridge y el
  boot-run usa `spawn_prepare()`; la tira de status lee `store.status()`.

### Verificación

- Gate `scripts/validate-fast.sh` **verde** (fmt, clippy `-D warnings`,
  check workspace, tests legos existentes, snapshots).
- Chequeo headless del plan (mutación vía store → binding) diferido a
  P1.2: el store se consume de verdad en WelcomeView/MainPanel (regla
  "sin tests" del usuario, mismo criterio que P1.0.2). Runtime real
  (drainer escribe señales) se verifica con el APK en tablet.

### Decisiones

- `sync_channel` de std en vez de tokio/crossbeam: el `Fn` plano del
  `set_interval` no puede pedir `&mut Receiver`; sin deps nuevas y la
  misma forma que el canal de qrush.
- `EVENTS` en `RwLock` por-engine (no global): un segundo engine
  reemplaza el sender en vez de publicar al vacío.
- Drop en canal lleno en vez de backpressure: el estado del entorno
  coalescea a lo último; las líneas de log son display-only.

---

## Hecho (2026-12-20): P1.0.2 — capa `src/ui/`

La capa de controles de la app (PLAN.md P1.0.2): implementa el feedback por
capas de DESIGN.md §2 y las reglas de §5 — nada de colores, radios ni
paddings en las llamadas; todo sale de los tokens de `theme.json`.

### Archivos (`src/ui/`, cableado en `src/lib.rs` como `pub mod ui`)

- **`icon.rs`** — familia **Lucide v1.94.0** (ISC; licencia en el archivo):
  `IconName` (Terminal, Cpu, Play, Check, X, RefreshCw, Loader, TriangleAlert)
  + `icon(name, size) -> Svg`. Trazos `stroke="currentColor"` (heredan el
  `text_color` del elemento de alrededor); tamaño en los atributos
  `width`/`height` del SVG (el layout de NSH los usa). Markup inline: el
  `svg` dibuja desde el primer frame.
- **`button.rs`** — envuelve el Button de `nsh_base` (comportamiento de la
  base; look y capas de feedback aquí):
  - `ButtonVariant` Primary/Secondary/Destructive/Ghost; `ButtonSize`
    Sm/Md/Lg/**Row** (fila de rail: 48 pt, ancho completo, el press
    profundiza el fondo en vez de escalar — DESIGN.md §1/§4).
  - Press: `scale(0.97)` con asentado suave (bezier 0.22/1/0.36/1) y
    `motion-fast` del theme; con `reduceMotion()` el escala se omite y
    entra un atenuado (DESIGN.md §1).
  - Hover: lavado translúcido (accent 0.6 para Ghost/Row; 0.88 del color
    de la variante para rellenos) — sin resize (DESIGN.md §2).
  - Focus ring único: `outline` 2 pt `ring` + offset 2 pt.
  - Disabled único: opacity 0.5 (la base rechaza los presses).
  - Builder: `button(variant, size, label).icon(..).on_press(..)
    .accessibility_label(..).build() -> ButtonElement`; los estados
    reactivos (`.disabled`, `.selected`, `.busy`, `.hit_slop`) se encadenan
    encima ligados a señales (P1.2).
- **`card.rs`** — `card(children)`: fondo `card`, hairline `border`, radio
  del theme, `p_4`. Sin hover (las cards no se elevan — §2).
- **`input.rs`** — envuelve el Input de `nsh_base`: borde `input`, error →
  `destructive`, el mismo focus ring del Button, disabled atenuado, 44 pt.
  `input(placeholder).on_change(..).error(..).disabled(..).build()`.
  Placeholder/caret/selección conservan los colores por defecto de la base
  (sus setters piden `Hsla` y no hay consulta pública de la apariencia
  actual — pulir en P1.2 si hace falta).
- **`badge.rs`** — `BadgeTone` Success/Warning/Destructive/Muted/Info;
  pill `rounded_full` (el único de la app), 12 pt, siempre con label (el
  estado nunca se comunica solo con color — §5). `success`/`warning` se
  leen con `theme().color(...)` (no son campos del Theme).
- **`mod.rs`** — re-exports + `motion_ms(token, fallback)` (pub(crate)):
  lee `theme().number(...)` (binding ligado al theme) con el valor base de
  DESIGN.md §1.

### Verificación

- Gate `scripts/validate-fast.sh` **verde**: fmt, clippy `-D warnings`,
  check workspace, tests legos existentes, snapshots.
- Scratch `/tmp/ui-check` (fuera del repo, mismo patrón que
  `/tmp/theme-check`): consume `nsh_app_arpia::ui` desde afuera y
  construye los 5 controles en todas sus variantes/estados (41
  construcciones). **Compila y enlaza** ✓; la construcción en runtime pide
  el runtime reactivo del engine ("no reactive runtime: signals are used on
  the engine thread") — esperado: los componentes se construyen dentro del
  engine, que es donde P1.1/P1.2 los usan.
- Check Android de libs: la capa es Rust+NSH puro (sin código de
  plataforma); CI lo verifica al empaquetar el APK.

### Decisiones

- `icon` hornea el tamaño en el markup (no `.w`/`.h` sobre el `Svg`): el
  `svg` de NSH layouta por los atributos `width`/`height`.
- `on_press`/`on_change` se guardan como `Rc<dyn Fn…>` (la UI de NSH es
  monohilo; el setter base no pide `Send`).
- Button devuelve el `ButtonElement` de la base y Card/Badge
  `impl IntoElement`: los estados reactivos se encadenan encima.
- Sin colores `Hsla` en Input (caret/selección/placeholder): no hay API
  pública de apariencia actual para resolver tokens — defaults de la base.

---

## Hecho (2026-12-20): dominio `com.alfredourquia95.arpia` + firmas + AAB para Play

Pedido del usuario: cambiar el dominio a `com.alfredourquia95.arpia` y agregar
firmas para dejar todo listo para Google Play.

### Cambio de application id

- `nsh.json` (`id`), `engine/src/services/env.rs` (const `PKG` de `work_dir()`),
  `src/main.rs` (`app_id` del bin desktop), README y PLAN.md §6.
- **Consecuencia en tablet:** es una app distinta — el APK nuevo instala como
  `com.alfredourquia95.arpia`, el entorno se re-descarga (Ubuntu Base + nsh
  0.10.1, ~120 MB) y la instalación vieja (`com.example.arpia`, con sus datos
  en `/data/data/com.example.arpia/arpia-env`) queda huérfana: desinstalarla a
  mano. El nombre de paquete es permanente en Play — este se eligió bien.

### Firmas

- Keystore ya existente: `/root/arpia-signing/arpia-release.jks` (alias
  `arpia`, SHA384withRSA, válido hasta 2054, self-signed "CN=Arpia Demo").
  Sirve como **upload key** de Play (el DN cosmético no afecta).
  **Respaldar el jks + password offline**: si se pierde, sin Play App Signing
  no hay forma de seguir publicando.
- Secrets de GitHub **configurados 2026-12-20** vía API (antes nunca se
  habían puesto — los APK salían con la debug key): `KEYSTORE_BASE64`,
  `KEYSTORE_PASS`, `KEY_ALIAS=arpia`. El workflow ya tenía la lógica de
  firmado; ahora `HAS_KEYSTORE=true` siempre.

### AAB para Play (verificado localmente con app mínima)

- `nsh package --target android --format aab --keystore … --key-alias arpia`
  (env `NSH_KEYSTORE_PASSWORD`). Prueba con app TSX mínima en `/tmp/aab-test`:
  el AAB sale **firmado con JAR signing** (`META-INF/MANIFEST.MF` +
  `ARPIA.SF/.RSA`), libs en `base/lib/<abi>/`.
- Inyección de uProot en AAB (probada de punta a punta con el asset real):
  `zip` de `base/lib/arm64-v8a/libuproot.so` → `zip -d "META-INF/*"` (firmas
  viejas) → `jarsigner` re-firma → `jar verified`. **No** apksigner (no firma
  AABs). `bundletool` 1.18.3 `validate` → exit 0 con la lib inyectada.
- `bundletool build-apks` NO se puede probar en esta VM: el sandbox no deja
  exec del `aapt2` que bundletool extrae (misma limitación que el SIGILL de
  uProot x86_64). Lo verifica CI (paso bundletool validate) y Play Console.
- CI (`build-android.yml`): pasos nuevos **Package AAB**, **Inject uProot into
  the AAB + re-sign**, **Validate AAB (bundletool)**, artifact
  `arpia-aab-arm64-v8a`; `release-checks` verifica el AAB (jarsigner +
  bundletool). El AAB **no** va al release público (se sube a Play Console
  desde el artifact del run).
- **versionCode:** subir `"build"` en `nsh.json` (hoy 1) en cada subida a Play.
- Pendiente del lado usuario (Play Console): crear la app con el package name,
  enrolar **Play App Signing** (recomendado; la upload key es este jks),
  subir el AAB del artifact, listing/política/privacidad.

### Decisión de chequeo P1.0.2 (capa `src/ui/`)

El usuario eligió la opción 1: verificación headless con **scratch fuera del
repo** (como `/tmp/theme-check`), sin tests nuevos — la regla "sin tests" gana
sobre el "test headless" que menciona el PLAN.md para el chequeo.

### AAB sacado de CI (pedido del usuario, 2026-12-20, tras ver el APK funcionando)

El usuario confirmó que el APK firmado del run 50649086646 funcionó en la
tablet y pidió quitar la generación del AAB ("aún no la voy a usar"). Se
eliminaron del workflow los pasos Package AAB / Inject AAB + re-firma /
Validate bundletool / artifact `arpia-aab-arm64-v8a` y la verificación AAB de
`release-checks`. **El flujo completo quedó en el commit `54e2d1b`** (historial)
y descrito arriba — re-agregarlo cuando se vaya a Play es traer esos pasos.
Los secrets de firma se quedan (firman el APK). El artifact del AAB del run 21
sigue descargable hasta 2027-03-20 por si acaso.

---

## Cerrado (2026-12-19): P1-T.6 — sesión PTY arranca en `projects/` + diagnóstico de binds

### Contexto del problema (descubierto hoy en tablet)

- La sesión de terminal (P1-T.5, `UprootPtyPort`) abre bash del guest, pero
  **los bind mounts `-b` no se ven dentro**: `ls /` no muestra `data` y
  `ls /data` da ENOENT.
- Evidencia de que los binds SÍ funcionan en modo exec: el probe P1-U.4 listó
  `projects: total 7 ...` dentro del guest (logs de sesión del 17/18 dic).
- Diferencia entre ambos modos: el probe pasaba `--workdir=<projects>` + cwd del
  host; la sesión PTY no pasaba ninguno. qrush-ide nunca probó `-b` en tablet.
- uProot embebido = 0.3.2 (`wahyuzero/uproot`); el fuente main (0.3.4) muestra
  que un bind con ruta absoluta se registra siempre (`uproot_add_bind_spec`),
  así que la causa raíz exacta sigue abierta — se aísla en dispositivo.
- El proyecto `spike-app` del probe vive en el host en
  `<work>/projects/spike-app` = `/data/data/com.example.arpia/arpia-env/projects/spike-app`.

### Cambio en curso

`engine/src/infra/pty.rs` (`UprootPtyPort`):

1. Sesiones sin cwd explícito arrancan en `<work>/projects` vía `--workdir`
   (la forma probada en dispositivo en P1-U.4). Se crea el dir si falta.
2. Doble propósito: **diagnóstico** — uProot resuelve `--workdir` a través del
   jail; si la sesión abre dentro de `projects/`, los binds están activos; si
   abre en `/`, el choral de binds en modo PTY está roto (root cause a buscar).

### Estado

- [x] Edición de `pty.rs` (sesión sin cwd → `--workdir=<work>/projects`, dir creado si falta)
- [x] Checks: fmt + clippy + check workspace verdes en host; `aarch64-linux-android` verde
      (de paso: arreglos de clippy del toolchain nuevo en `terminal.rs`/`lib.rs`, commit aparte)
- [x] Actualizar PLAN.md (entrada P1-T.6)
- [x] Commit (commit-craft), push (`2ebe221..441660b`) y **APK de CI instalado en tablet**
- [x] **Evidencia en tablet 2026-12-19 (P1-T.6 RESUELTO):** la sesión abre directo en
      `/data/data/com.example.arpia/arpia-env/projects` y los **binds están activos**
      (`cd ..` + `ls` muestra `projects` y `ubuntu`; dentro se ve el rootfs completo).
      El `--workdir` era la pieza que faltaba para que los mounts se hicieran visibles
      en modo PTY (causa raíz interna en uProot 0.3.2 no aislada; comportamiento correcto).
- [x] **Resuelto 2026-12-19:** la descarga de nsh falló por el wifi del usuario
      (conexión lenta, 85 MB a mitad de stream). El usuario reintentó y
      **preparó/verificó el entorno completo**: `ubuntu/`, `projects/` y
      `spike-app/` dentro — todo funciona en tablet.
- [x] **Implementado 2026-12-20 (P1-T.7): DNS del guest.**
      `ensure_guest_resolv_conf` en `infra/distro.rs` escribe un
      `/etc/resolv.conf` real (8.8.8.8/1.1.1.1) en el rootfs — idempotente,
      no toca uno que ya tenga nameservers, reemplaza el symlink colgante de
      Ubuntu Base. Llamado desde `ensure_ubuntu_rootfs` (ambas rutas) y desde
      `UprootPtyPort::spawn` (una instalación anterior al fix sana en la
      siguiente sesión sin re-preparar). Gate + tests existentes verdes.
- [ ] Pendiente de evidencia en tablet (tras el APK): `apt update` resuelve y
      descarga índices dentro del guest.
- [ ] Pendiente (decidido con usuario 2026-12-19): run de arranque automático
      (prepare idempotente al iniciar la app, con progreso en UI).

---

## Cerrado (2026-12-20): actualización a nsh 0.10.1 + uProot 0.3.4

Pedido del usuario: "actualizar todo el proyecto arpia a nsh 0.10.1, y usar la
última versión de uproot".

### Cambios hechos

- `Cargo.toml`: deps `nsh-core`, `nsh-base`, `nsh-platform-{linux,macos,windows}`
  0.9.0 → **0.10.1** (compila sin ruptura de API).
- `.github/workflows/build-android.yml`: `NSH_VERSION=v0.9.0` → `v0.10.1` (2 sitios).
- `engine/src/infra/toolchain.rs`: `NSH_CLI_VERSION` 0.10.1, URLs v0.10.1 y
  SHA-256 nuevos tomados de los assets `.sha256` oficiales de la release:
  - arm64: `5930aa77a4ad1d809f06dabf4dafd65f474e6ac0e751d51923c14e68a4e3acbf`
  - x86_64: `2db39dbf996459f477d34d7ab95e730ec4af1902965fd0b6cb9ea34bc1a18ed6`
- **Upgrade path en `ensure_nsh_toolchain`:** el fast path ahora lee el marker
  (`.arpia-nsh-toolchain-ready`); si registra otra versión, borra el árbol
  viejo y re-descarga. Sin esto, la tablet se quedía sirviendo el CLI 0.9.0
  cacheado para siempre. Marker ausente = instalación pre-marker = se confía
  (así pasa el test existente `cached_toolchain_skips_network_and_is_idempotent`).
- `engine/assets/uproot-{aarch64,x86_64}`: binarios **uProot 0.3.4**
  (`wahyuzero/uproot`, release 2026-12-12), sha256 verificados contra el
  `SHA256SUMS` oficial (aarch64 `6b6e0f7c…`, x86_64 `9d72af26…`). ABI sigue v3
  y el uso `uproot -r <rootfs> …` es idéntico — sin cambios de argv.
- `engine/src/infra/container.rs`: comentario de tamaños (787/918 KB).
- `README.md` y `PLAN.md` (§1 regla de pins): versión actual 0.10.1.
- **P1-T.8 (pedido del usuario):** `nsh` alcanzable por nombre dentro del
  guest — el prepare crea el symlink `<rootfs>/usr/local/bin/nsh` →
  `<work>/nsh/bin/nsh` (`ensure_guest_nsh_link` en `services/env.rs`,
  unix-only). Antes solo funcionaba con la ruta completa
  `/data/data/com.example.arpia/arpia-env/nsh/bin/nsh --version`.

### Verificación hecha

- Tarball nsh 0.10.1 x86_64 descargado y sha256 verificado contra el `.sha256`
  oficial; estructura confirmada: extrae `nsh/bin/nsh` + `nsh/runtime/` (igual
  que 0.9.0, compatible con `TOOLCHAIN_DIR`).
- Binarios uproot 0.3.4 sha256 OK; `uProot 0.3.4 (ABI v3)` en las strings.
  (El x86_64 da SIGILL en esta VM — mismo comportamiento que 0.3.2, limitación
  del host, no regresión; la verificación real es en tablet.)
- Gate host: fmt + clippy + check verdes; suite existente de tests pasa
  (11 engine + 5 core + contract/service 8).
- **Convención del check Android (corregida 2026-12-20):** el bin desktop de
  la raíz (`nsh-app-arpia`, `src/main.rs`) tiene un `compile_error!`
  intencional para targets no-desktop (Android se consume vía cdylib/lib +
  entrada TSX; CI construye con `nsh package --target android`, que nunca
  compila ese bin). Por eso `cargo check --workspace --target
  aarch64-linux-android` SIEMPRE falla en el bin — los reportes "verdes"
  anteriores fueron un artefacto del filtro grep. El check correcto es:
  `cargo check -p arpia-engine -p nsh-app-arpia --lib --target
  aarch64-linux-android` (con wrappers NDK) — verde.

### Pendiente

- [x] Commit (commit-craft), push (`441660b..42e9cc3`, 2026-12-20) y **APK de
      CI generado** (run 50568987974, success, artifact `arpia-apk-arm64-v8a` 7 MB).
- [x] Fix 0644 + docs pusheados (`42e9cc3..2563461`, 2026-12-20); **APK de CI
      generado** (run 50576126906, success, artifact `arpia-apk-arm64-v8a` 7 MB).
      Con este APK, una instalación desde cero queda operativa sin chmod manual.

## En progreso (2026-12-20): P1.0.1 theme.json (casi cerrado) + P1.0.3 DESIGN.md (cerrado)

El usuario decidió: **usar la paleta de qrush-ide** ("QRUSH Midnight",
`/workspace/qrush-ide/theme.json`) como base de Arpía.

### P1.0.1 — theme.json

- Creado `/workspace/arpia/theme.json`: roles shadcn completos (light/dark)
  con los valores exactos de qrush + tokens propios:
  - git: `git-modified/untracked/ignored` (de qrush) + nuevos `git-deleted`
    (rojo), `git-renamed` (sky), `git-conflict` (violeta) — overlays M/A/D/U
    de la Fase 2.
  - PR (Fase 3): `pr-open` (verde), `pr-merged` (violeta), `pr-closed` (rojo),
    `pr-draft` (gris). Checks reusan success/warning/destructive.
  - motion (números, `theme().number(...)`), set afinado a la app (herramienta
    operativa densa, tablet; núcleo 150–200 ms del PLAN.md):
    `motion-instant` 120, `motion-fast` 150, `motion-base` 200, `motion-slow`
    300, `motion-stagger` 50, `motion-distance-sm` 4, `-md` 8, `-lg` 16.
    Los easings son convención de DESIGN.md (el parser solo guarda
    colores/números/fuentes).
- `nsh.json`: añadida `"theme": "theme.json"`. `appearance` sin fijar (sigue
  al sistema; qrush fuerza dark — decisión aparte).
- Validación: scratch en `/tmp/theme-check` (fuera del repo) con
  `Theme::from_json_lenient` — cero claves ignoradas, radius 8pt, font-mono,
  14 tokens custom + 8 números de motion en ambas apariencias.
- `nsh check` HECHO y verde (exit 0, "✓ No type errors"; el build
  completo tardó 2h29m — primera codegen entera en esta VM, ya cacheada).
- **Pendiente del chequeo P1.0.1:** capturas light/dark — esta VM no tiene
  DISPLAY (GTK host imposible); irán en la tablet o en máquina con pantalla.

### P1.0.3 — DESIGN.md (HECHO 2026-12-20)

`/workspace/arpia/DESIGN.md`: documento normativo escrito ANTES del código de
las pantallas (requisito de las guías). Contenido:

1. Tokens de motion (tabla + easings como convención + escalas de press/enter
   + regla global de reduced motion).
2. Feedback por capas de los controles (lo que implementará la capa `ui` de
   P1.0.2: hover wash, press 0.97/0.95, swap de glyph, label fade+rise).
3. **Motion inventory de WelcomeView** (14 filas: las 9 clases de cambio de la
   guía, herramienta+tokens y reduced motion por fila; highlights: dot
   respirante del prepare, barra scaleX, oleada de propuestas, cross-fade de
   salida).
4. **Motion inventory de MainPanel** (15 filas; highlights: selección
   deslizante del rail —motion firma—, cross-fade entre secciones hermanas,
   oleada cap 10–12 filas, skeleton que cede, ticks de datos SIN motion).
5. **Checklist de acabado** adaptado (tablet/Rust/light+dark; incluye la
   decisión de reemplazar los `✓`/`✗` de texto por Badge/Icon de `ui` al
   mudarse la tira de estado al panel).
6. Verificación: revisión contra las guías hecha al escribirlo; rows "verificar
   en la app" diferidas a P1.2.

PLAN.md: P1.0.3 marcado [x] con evidencia.

## Definición acordada (2026-12-20): bienvenida + panel principal

El usuario redefinió la primera configuración de la UI (reemplaza el
WorkspaceStartView de tarjetas del plan anterior). Decisiones suyas:

1. **"Iniciar" espera el entorno** — el botón de bienvenida muestra el
   progreso del boot-run y solo navega cuando el entorno está listo
   (error → reintento). Requiere una señal de estado estructurado del
   prepare (hoy solo hay líneas de log) — encaja con P1.1 (AppStore/bridge).
2. **Bienvenida en cada arranque** (landing de la app).
3. **Rail izquierdo** en el panel principal (archetype "sidebar workspace"
   de las Design Guides NSH: navegación estable + área flex-1).
4. **Rail v1 solo con Terminal + Procesos** — sin placeholders. Terminal =
   el hub P1-T tal cual. Procesos = lista de procesos del guest leída de
   /proc vía exec (Ubuntu Base no trae procps), v1 solo lectura.

PLAN.md reescrito: P1.2 nueva (WelcomeView, MainPanel, Terminal, Procesos),
P1.3 (flujo de creación con plantillas) DIFERIDO a una futura sección
"Proyectos" (Fase 2 del maestro), P1.0.3 apunta a WelcomeView/MainPanel.

**Orden de implementación (sin cambios):** P1.0 cimientos (theme.json,
capa src/ui/, DESIGN.md) → P1.1 estado/bridge → P1.2 pantallas nuevas.

---

## Cerrado (2026-12-20): P1-T.9 — run de arranque automático

### Cambio

- `src/spike.rs`: `spawn_prepare(&Arc<SpikeLog>) -> bool` con compuerta
  `PREPARE_IN_FLIGHT: AtomicBool` — una sola corrida de prepare a la vez;
  si ya hay una en vuelo, reporta "preparación ya en curso…" en vez de
  pelearse por el work dir. El flag se libera al terminar (éxito o fallo;
  el servicio ya reporta ambos por el log).
- `src/lib.rs`: el hook de arranque `Once` dentro de `App()` dispara
  `spawn_prepare` una vez por proceso (con entorno listo = stats de markers
  + symlink, ~4 líneas sin red; instalación fresca = bootstrap completo con
  progreso 5%). El botón "Preparar entorno" usa la misma compuerta. Status
  inicial: "Comprobando el entorno…".
- El probe **sigue manual** a propósito: recrea `spike-app` en cada corrida
  (lo borra y regenera) y no debe correr en cada arranque.
- PLAN.md: entrada P1-T.9 **cerrada con evidencia** (tablet 2026-12-20, APK
  del run 50577757871: al abrir la app sin pulsar nada el prepare corre solo
  y termina; usuario confirma "excelente funcionó").

### Estado

- [x] Código + gate verde (fmt, clippy `-D warnings`, check host, check
      Android de libs, 11 tests engine).
- [x] Commit `5eb994f` pusheado (`2563461..5eb994f`), CI success, APK
      verificado en tablet.
- **Con esto cierran todas las tareas T de Fase 1 (P1-T.5…T.9).** Siguiente
  bloque del plan normativo: **P1.0 — cimientos de UI** (theme.json light/dark,
  capa `src/ui/`, DESIGN.md) — obligatorio antes de cualquier pantalla nueva.
- [x] **Evidencia en tablet 2026-12-20 (APK de la actualización):**
      `nsh --version` → `nsh 0.10.1 (b799cb0)` (el marker 0.9.0 disparó el
      re-descarga y el symlink P1-T.8 funciona por nombre); probe
      `✓✓ entorno confirmado`.
- [x] **DNS/apt cerrado (P1-T.7 con segundo hallazgo):** el resolv.conf del
      fix salió con modo 0600 (umask de la app) y el método http de apt corre
      sandbox como `_apt`, que no puede leerlo → mismo error
      "Temporary failure resolving" pese a que `getent` (root) resolvía. Con
      `chmod 644` manual en tablet, `apt update` descargó **39.1 MB en 9 s
      (4500 kB/s)** — la red del guest está operativa de punta a punta. El fix
      definitivo (normalizar 0644 en cada llamada) va en el commit
      `fix(engine): modo 0644 del resolv.conf del guest`.
- [x] **Siguiente (decidido con usuario 2026-12-19): run de arranque
      automático** — HECHO como P1-T.9 (sección cerrada arriba).

### Decisiones tomadas hoy

- Usuario eligió la opción B (cambio de código + APK nuevo) sobre el diagnóstico
  manual con adb `run-as`.
- Flujo de producto acordado: preparar entorno (una vez) → terminal operativa en
  `projects/` → `apt install` de dependencias → run de arranque automático después.

---

## Cerrado recientemente

- **P1-T.5** (PTY uProot en Android): cerrada 2026-12-19 con sesión viva en
  tablet; Queda pendiente solo el fix de binds de arriba (P1-T.6).
- **P1-T.1–T.4**: terminal multisesión (ver PLAN.md).
- **P1-U.1–U.4**: entorno real uProot + Ubuntu (ver PLAN.md §10).