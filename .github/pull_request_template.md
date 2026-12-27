## Qué y por qué

<!-- Entregable de este PR y por qué. Referenciar la fase (P1.x.y) si aplica. -->

**Nivel:** T1 / T2 / T3 <!-- AGENTS.md "Ritmo adaptativo": T1 docs/metadata/assets,
T2 código acotado, T3 grande o sensible. Marca el ciclo y la revisión obligatoria. -->

<!-- Fase laboratorio: para ver un cambio NO hace falta abrir PR. Push a la rama
     → Actions → artifact `arpia-apk-arm64-v8a` (versionName 0.1.0-lab.<run>,
     versionCode=<run>; BUILD_INFO.txt trae commit + sha256). El PR se abre
     cuando el APK ya pasó la tablet, para integrar a main. -->

## Resultados medibles (+N)

<!-- Fila del ledger: metrics/<fase>-<fecha>.jsonl — cmd + verdict.
     Cada resultado medible suma +1; lo que no se midió, no existe. -->

## Checklist

**Común (todo nivel):**
- [ ] `scripts/validate-fast.sh` verde en local (`scripts/pre-pr.sh` lo corre + rama al día)
- [ ] Merge: squash (`gh pr merge <n> --squash --delete-branch`)

**T2 (código acotado) — además:**
- [ ] Ledger (`metrics/`) y `TRABAJO.md` actualizados
- [ ] `MAPA.md` actualizado (si el PR mueve/agrega funcionalidad)
- [ ] Check `build (arm64-v8a)` verde en el HEAD (run push que subió el artifact `arpia-apk-arm64-v8a`)
- [ ] APK de la rama probado en tablet por el socio → "mergeale" (si cambia comportamiento)
- [ ] Revisión `pr-review-expert` — sin MUST FIX abiertos

**T3 (grande o sensible) — además:**
- [ ] `adversarial-reviewer` sin MUST FIX abiertos
- [ ] ADR en `docs/adr/` si la decisión es irreversible
- [ ] Smoke headless canónico si toca kill/pipes/framing/contenedor: `bash scripts/smoke/run.sh` (salida en el ledger)
