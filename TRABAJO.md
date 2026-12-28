# TRABAJO — Arpía

Archivo de trabajo vivo: resume qué se está haciendo y qué queda pendiente, para
no perder contexto si se cierra la sesión del agente o el IDE jcode.
Complementa a `PLAN.md` (plan normativo), a `proyecto-arpia.txt` (fuente de verdad) y a `FUTURO.md` (futuras implementaciones aún no comprometidas).
Regla del proyecto: **sin tests, solo checks** (`cargo fmt --check`, `clippy`,
`cargo check --workspace --all-targets`, y check del target Android).

---

## Estado actual (2026-12-27): **fase laboratorio — APK de preview por push**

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

**Siguiente paso del proyecto (sin asignar):** P1.4.3 (guest RAM) u otra cosa
que decida el socio — ver `FUTURO.md` y `PLAN.md`. Para cualquier cambio de UI:
rama → push → artifact → tablet → iterar → PR cuando apruebe.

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
