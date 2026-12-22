# Escenarios versionados del smoke de arpia-inspect (fase 3, tooling P1.4).
#
# Formato: nombre|timeout_s|comando|patrones_esperados_separados_por_;
# - Cada patrón es una ERE (grep -E) que DEBE aparecer en la salida
#   (stdout+stderr). Lista vacía = pasa sólo con exit code 0.
# - Los comandos corren desde la raíz del repo con el binario debug ya
#   construido (run.sh lo reconstruye si el fuente es más nuevo).
# - Todo escenario acotado (timeout) y sin estado persistente: kill-lab
#   limpia sus procesos; sim/watch/daemon matan su agente al terminar.
#
# Criterio de cada escenario (la "salida esperada" versionada):
#   procs           — header de memoria + tabla con al menos una fila de pid
#   mem             — MemAvailable leído de /proc/meminfo
#   tree            — cadenas ppid; basta exit 0 (el filtro varía por host)
#   daemon          — agente real por stdio: versión en hello_ack + snapshot
#   sim             — ProcFeed REAL de la app: loaded=true + filas
#   watch           — espejo streaming de deltas
#   kill-lab-plain  — kill end-to-end: ack_ok=true + gone=true + state
#                     reportado por el agente (P1.4.4) (~15 s)
#   kill-lab-zombie — regresión P1.4.4: el zombie absorbe SIGTERM, el
#                     ack declara state=zombie y la fila persiste
#                     (gone=false) hasta que el padre reapienta (~15 s)
#   kill-lab-stopped — regresión P1.4.5: objetivo con SIGTERM en SIG_IGN
#                     (bash trap+exec) → el daemon debe escalar a SIGKILL
#                     y reportar state=killed (≥500 ms = dos presupuestos)
#   cpu-burn        — regresión P1.4.6: el agente lee utime+stime de
#                     /proc/pid/stat (off-by-one corregido); quemador
#                     user-mode puro debe reportar >50 % (pre-fix: 0.0 %)
#   exec-lab        — regresión P1.4.6: el timeout de exec/one_shot mata
#                     el grupo (pre-fix: un nieto sostenía los pipes y el
#                     resultado llegaba a los 8080 ms con timeout 800)
#   feed-kill       — P1.4.4b: el ProcFeed real remueve la fila viva
#                     (gone) y cuenta el zombie como muerto (~20 s)
#   diff-self       — mismo ledger contra sí mismo => identical=true
SCENARIOS=(
  "procs|20|target/debug/arpia-inspect procs|MEM MemTotal=[0-9]+kB;PID +PPID +NAME;^[0-9]+ "
  "mem|20|target/debug/arpia-inspect mem|MemAvailable +[0-9]+ kB"
  "tree|20|target/debug/arpia-inspect tree|"
  "daemon|45|target/debug/arpia-inspect daemon --wait-ms 1500|DAEMON host-direct: agente [0-9.]+;snapshot=[0-9]+ procesos"
  "sim|45|target/debug/arpia-inspect sim --wait-ms 2000|SIM ProcFeed\+host-direct: [0-9]+ rows;loaded=true"
  "watch|45|target/debug/arpia-inspect watch --wait-ms 2000|WATCH host-direct: [0-9]+ procs"
  "kill-lab-plain|90|target/debug/arpia-inspect kill-lab plain|KILL-LAB host-direct;plain \[OK\];ack_ok=true;gone=true;state=gone"
  "kill-lab-zombie|90|target/debug/arpia-inspect kill-lab zombie|KILL-LAB host-direct;zombie \[OK\];ack_ok=true;state=zombie;gone=false"
  "kill-lab-stopped|90|target/debug/arpia-inspect kill-lab stopped|KILL-LAB host-direct;stopped \[OK\];ack_ok=true;state=killed;gone=true"
  "cpu-burn|60|target/debug/arpia-inspect cpu-burn|CPU-BURN host-direct;cpu-burn \[OK\];max_cpu="
  "exec-lab|60|target/debug/arpia-inspect exec-lab|EXEC-LAB host-direct;exec \[OK\];killed=true;duration_ms="
  "feed-kill|90|target/debug/arpia-inspect feed-kill|FEED-KILL;feed-kill \[OK\]"
  "diff-self|20|target/debug/arpia-inspect diff metrics/P1.4.1-daemon-20261222.jsonl metrics/P1.4.1-daemon-20261222.jsonl|identical=true"
)