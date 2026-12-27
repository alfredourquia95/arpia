# 2026-12-27 — Proceso simplificado y Release v1.0.0

Sesión de revisión de productividad: tras mirar GitHub y opinar sobre el flujo,
el socio aprobó acomodar el proceso para avanzar con menos coste por ciclo y
con una referencia permanente de cada APK aceptado. Todo el detalle medible está
en `metrics/proceso-20261227.jsonl`.

## PR #7 — proceso simplificado (`36eec52`, squash)

- `scripts/check-nsh-version.sh` cruza las 5 superficies de versión de NSH (en
  el gate `validate-fast.sh`); `scripts/pre-pr.sh` frena árbol sucio, rama
  atrasada, cambio de app sin bump de `nsh.json` sobre main o ledger/TRABAJO
  ausentes (rojo probado en clon aparte).
- `validate-fast.sh` sin `cargo check` ni `cargo test` duplicados.
- CI: `concurrency` cancela runs viejos de PR (verificado en vivo); descargas
  de NSH verificadas por SHA-256 (tarball fuente + CLI x86_64); los tags
  siempre construyen; `release-checks` con permisos de Release.
- `release-checks` publica el APK + `.sha256` con `gh release create`
  (`nsh update-manifest` fallaba siempre: exige `"updater"` en `nsh.json`, que
  todavía no existe; ver MAPA §5).
- Docs: WIP=1 + rebase antes de push, checklist T1/T2/T3, cierre documental
  único por PR/sesión, tag del merge commit aceptado = Release permanente.
- Runs: PR ✓ `52047221398`, main ✓ `52053540126`.

## Primer tag `v1.0.0` — ROJO en `release-checks` (`52064135223`)

- `build (arm64-v8a)` ✓; `release-checks` falló en `nsh test`:
  `App.test.tsx` seguía esperando textos del spike viejo ("Arpía — entorno
  Linux", "Preparar entorno", "Probar contenedor") y la UI raíz es ahora la
  WelcomeView. `nsh test` tardó 15m38s en frío (compila app + runner headless
  en el target de Cargo).
- No se publicó Release (el fallo ocurrió antes del paso `Release APK`), así
  que el tag `v1.0.0` se pudo mover una vez corregido sin reescribir historia
  publicada.

## PR #8 — smoke actualizado (`14c559f`, squash)

- `App.test.tsx` asserta textos deterministas de `src/welcome.rs` L83/89/103/111
  (sin el estado asíncrono del entorno).
- `release-checks`: `cache-on-failure: true` en `rust-cache` para no perder
  ~16 min de compilación si el gate falla.
- `MAPA.md` §5: trampa verificada (`nsh test` solo corre en tags; al cambiar
  textos de `welcome.rs`, actualizar `App.test.tsx`; `update-manifest` exige
  updater).
- Revisión `pr-review-expert`: APPROVE, 0 MUST FIX (solo nit de reflow en
  MAPA). CI del PR ✓ `52069834600` (build 11m30s; `release-checks` skipped por
  diseño en PR).

## Tag `v1.0.0` definitivo — verde y Release publicado

- Tag `v1.0.0` movido a `14c559f` y empujado (`03305c2` anotado → `14c559f`).
- Run del tag `52072191933` ✓: `build (arm64-v8a)` 12m41s, `release-checks`
  16m17s (`nsh test` 12m39s, RustSec 2m35s, Release APK 3s).
- Run de main `52071919852` ✓ (13m12s).
- **Release:** https://github.com/alfredourquia95/arpia/releases/tag/v1.0.0
  - `arpia-v1.0.0-arm64-v8a.apk` — 9,979,577 bytes
  - `arpia-v1.0.0-arm64-v8a.apk.sha256` —
    `b2f0fa42972031523320a57b8d77b7f2dcb7365ce4cd068bc3ac13d097c15384`
- Build 4 (icono adaptativo) ya aceptado en tablet; el release no cambia código
  de app respecto al APK aceptado.

## Lecciones

- El smoke headless solo se ejecuta al taggear: un cambio de textos de UI que
  no se refleje en `App.test.tsx` no se destapa hasta el release. Queda anotado
  en MAPA §5; no se añade a PR CI por coste (~16 min en frío por PR).
- `nsh test` es la parte cara de `release-checks`: cachearla tras el primer tag
  verde y con `cache-on-failure` evita repetirla en cada intento.
