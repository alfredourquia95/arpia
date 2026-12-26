# BACKLOG.md — deuda conocida, con disparador

Trabajo que **ya sabemos** que hay que hacer (o deshacer) y que **no** estamos
haciendo ahora. No confundir con `FUTURO.md`: ahí van ideas nuevas todavía sin
comprometer; aquí va deuda identificada, con la condición exacta que la activa.

**Regla: todo ítem necesita un disparador comprobable.** "Cuando upstream lo
arregle" no es un disparador — es una intención. "Cuando
`scripts/check-ime-patch.sh` salga **2**" sí lo es: alguien lo corre, sale un
número, y la decisión se toma sola. Un ítem sin disparador no es backlog, es
ruido, y el ruido se olvida.

| ID | Qué | Disparador | Cómo se comprueba | Evidencia |
|---|---|---|---|---|
| **B.1** | Quitar `patches/nsh-ime.patch`. Con él se va también el checkout vendor `nsh/` (gitignored), las 5 deps `nsh-*` por path y el paso del CI que reconstruye el árbol desde el tarball del tag | `scripts/check-ime-patch.sh` sale **2** → el parche ya no aplica, upstream movió `term/` | El mismo script (baja el tarball del tag y aplica el parche en seco). **Hoy sale 0 en v0.11.1**: el parche aplica limpio y el bug sigue | `metrics/P1.5.9-20261225.jsonl`; la historia de P1.5.9 está en `docs/historial/` |
| **B.2** | Volver a meter el **AAB para Play** en el CI: implementado y verificado el 2026-12-20 (`54e2d1b`), quitado a pedido del socio hasta que haga falta | Decidir publicar en Play Store | Local: `bundletool validate` + re-firma con `jarsigner` (el AAB sale con JAR signing; apksigner no firma AABs). No hay job que lo verifique | `PLAN.md` §6 — keystore fuera del repo, respaldar offline |

## Cómo se mantiene

- Cuando un disparador se dispara: **actuar y quitar la fila** (o dejarla
  marcada como hecha con su referencia al ledger). Una fila hecha para siempre
  es la misma carga muerta que este archivo intenta evitar.
- Si aparece deuda nueva, entra aquí **con su disparador**. Si no se le puede
  escribir uno, o es `FUTURO.md` (idea) o es trabajo de ahora.
- Nada de esto sustituye al ledger: `metrics/` guarda la evidencia de lo que
  se midió; esto guarda lo que **todavía no** se hizo.