## Qué y por qué

<!-- Entregable de este PR y por qué. Referenciar la fase (P1.x.y) si aplica. -->

**Nivel:** T1 / T2 / T3 <!-- AGENTS.md "Ritmo adaptativo": T1 docs/metadata/assets,
T2 código acotado, T3 grande o sensible. Marca el ciclo y la revisión obligatoria. -->

## Resultados medibles (+N)

<!-- Fila del ledger: metrics/<fase>-<fecha>.jsonl — cmd + verdict.
     Cada resultado medible suma +1; lo que no se midió, no existe. -->

## Checklist

- [ ] `scripts/validate-fast.sh` verde en local
- [ ] Ledger (`metrics/`) y `TRABAJO.md` actualizados
- [ ] `MAPA.md` actualizado (si el PR mueve/agrega funcionalidad)
- [ ] CI verde en este PR — artifact `arpia-apk-arm64-v8a` para probar en tablet
- [ ] `nsh.json` → `build` subido (si cambió código del app; rebase + bump si hay otro PR abierto con cambio de app)
- [ ] Revisión `pr-review-expert` (y `adversarial-reviewer` si es grande/sensible) — sin MUST FIX abiertos
- [ ] Prueba en tablet por el socio (si cambia comportamiento) → "mergeale"
- [ ] Merge: squash (`gh pr merge <n> --squash --delete-branch`)