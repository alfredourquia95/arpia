## Qué y por qué

<!-- Entregable de este PR y por qué. Referenciar la fase (P1.x.y) si aplica. -->

**Nivel:** T1 / T2 / T3 <!-- AGENTS.md "Ritmo adaptativo": T1 docs/metadata/assets,
T2 código acotado, T3 grande o sensible. Marca el ciclo y la revisión obligatoria. -->

## Resultados medibles (+N)

<!-- Fila del ledger: metrics/<fase>-<fecha>.jsonl — cmd + verdict.
     Cada resultado medible suma +1; lo que no se midió, no existe. -->

## Checklist

**Común (todo nivel):**
- [ ] `scripts/validate-fast.sh` verde en local (`scripts/pre-pr.sh` lo corre + rama al día + build)
- [ ] Merge: squash (`gh pr merge <n> --squash --delete-branch`)

**T2 (código acotado) — además:**
- [ ] Ledger (`metrics/`) y `TRABAJO.md` actualizados
- [ ] `MAPA.md` actualizado (si el PR mueve/agrega funcionalidad)
- [ ] CI verde en este PR — artifact `arpia-apk-arm64-v8a` para probar en tablet (si cambia comportamiento)
- [ ] `nsh.json` → `build` subido si cambió código de app
- [ ] Revisión `pr-review-expert` — sin MUST FIX abiertos
- [ ] Prueba en tablet por el socio (si cambia comportamiento) → "mergeale"

**T3 (grande o sensible) — además:**
- [ ] `adversarial-reviewer` sin MUST FIX abiertos
- [ ] ADR en `docs/adr/` si la decisión es irreversible
- [ ] Smoke headless canónico si toca kill/pipes/framing/contenedor: `bash scripts/smoke/run.sh` (salida en el ledger)
