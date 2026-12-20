# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo) y `proyecto-arpia.txt` (fuente de verdad).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## En progreso (2026-12-19): P1-T.6 — sesión PTY arranca en `projects/` + diagnóstico de binds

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
- [ ] **NUEVO (tableta, 2026-12-19): `Preparar entorno` falla descargando el toolchain nsh:**
      `✗ fallo al preparar: io error: failed while downloading
      https://github.com/longbridge/nsh/releases/download/v0.9.0/nsh-linux-arm64...`
      (texto cortado en la transcripción del usuario). Ubuntu sí bajó (30 MB, cdimage);
      nsh (85 MB, github) se corta a mitad de stream. El work dir quedó con
      `projects/` y `ubuntu/` pero **sin `nsh/`**. Pendiente: el error completo
      (causa tras la URL) y reintento (prepare es idempotente); si persiste,
      agregar reintentos con backoff en `fetch_verified_tarball`.
      El terminal NO depende de nsh (bash del rootfs), así que se puede seguir probando.
- [ ] Pendiente: probar `apt update` dentro del guest (red/DNS de uProot) — último
      requisito para que la terminal sea "operativa" de verdad
- [ ] Pendiente (decidido con usuario 2026-12-19): run de arranque automático
      (prepare idempotente al iniciar la app, con progreso en UI) — DESPUÉS de
      arreglar el bind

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