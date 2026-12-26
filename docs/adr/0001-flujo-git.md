# ADR-0001 — Flujo git colaborativo: ramas, PRs y squash

- **Estado:** aceptado (2026-12-26)
- **Deciden:** el socio (alfredourquia95) + agentes (Ante, jcode)
- **Contexto de la decisión:** pedido explícito del socio — "trabajar como
  trabajaría un equipo de colaboradores", metodología "ágil, ordenada, rápida,
  eficiente y colaboradora" para arrancar la evolución de Arpía como futuro IDE.

## Contexto

Arpía se desarrolló con pushes directos a main (APK automático por ciclo,
aceptación en tablet). Con varios agentes colaborando (jcode, Ante, futuro
Codex) y la meta de "futuro IDE", se necesita: main siempre lista, cambios
trazables, y validación en tablet **antes** de fusionar, no después.

## Decisión

1. **main protegida**: sin push directo; cambios solo vía PR con CI verde
   (check requerido `build`, strict). Excepción: commits docs-only
   (`*.md`, `metrics/`) con `[skip ci]` en el asunto — GitHub Actions no lo
   soporta nativo, se implementa con condición a nivel de job.
2. **Una rama por entregable** (`feat/…`, `fix/…`, `chore/…`, `docs/…` + fase
   P1.x.y) = un PR = un resultado medible (+1 al ledger `metrics/`).
3. **CI en PRs**: trigger `pull_request` que construye el APK firmado
   (artifact `arpia-apk-arm64-v8a`) para que el socio lo side-load en tablet y
   pruebe antes de mergear; `paths-ignore` en docs/metrics para no gastar
   ~15 min de CI en PRs de documentación.
4. **Revisión**: `pr-review-expert` en todo PR; `adversarial-reviewer` en los
   grandes (>~300 líneas) o sensibles (kill, pipes, framing, contenedor).
   MUST FIX resueltos antes del merge.
5. **Squash merge** con historia lineal (título = conventional commit, < 72
   chars). El detalle de fase vive en TRABAJO.md y el ledger, no en la
   historia de git.
6. **Number de build**: PRs que cambian código del app suben `build` en
   `nsh.json`; dos PRs abiertos con cambio de app → el segundo rebasa y sube
   otro (+1).
7. **ADRs** en `docs/adr/` para decisiones irreversibles (este ADR; vendor vs
   checkout; kills rechazados).
8. **Protección**: `enforce_admins: false` para permitir la excepción
   docs-only; sin force-push ni borrado de main.

## Consecuencias

- (+) main siempre instalable; prueba en tablet pre-merge; agentes en paralelo
  sin pisarse (`git-worktree-manager`: 1 agente = 1 worktree = 1 rama);
  historia trazable y reversible.
- (−) Más fricción por cambio (rama + PR + revisión); ~15 min de CI por PR con
  cambio de código (mitigado con `paths-ignore`, sccache y rust-cache); hay
  que resistir la viejaCostumbre del push directo.
- **Alternativas rechazadas**: push directo a main con revisión posterior (lo
  que veníamos haciendo — main no siempre estuvo lista y el fix IME "roto"
  llegó a tablet sin probar); rama `develop` permanente (overkill para un repo
  + una tablet); merge commits (historia ruidosa para un flujo squash).