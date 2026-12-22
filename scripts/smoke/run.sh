#!/usr/bin/env bash
# Smoke versionado de arpia-inspect (fase 3, tooling P1.4).
#
# Uso: bash scripts/smoke/run.sh [escenario ...] [--jsonl ARCHIVO]
#   escenarios : nombres de scenarios.sh (default: todos)
#   --jsonl F  : append de un registro JSONL por escenario al ledger
#               (formato {ts_ms, cmd:"smoke", payload:{scenario, pass,
#               duration_s, missing_patterns}}) para medir la serie.
#
# Cada escenario = comando acotado + patrones de salida esperada
# (scenarios.sh). NO es parte de validate-fast.sh: los escenarios tocan
# al agente real y matan procesos (costos ~1-2 min la suite completa).
# Exit: 0 si pasan todos, 1 si falla alguno, 2 si no puede correr.
set -u
cd "$(dirname "$0")/../.." || exit 2

BIN=target/debug/arpia-inspect
if [[ ! -x "$BIN" || engine/src/bin/arpia-inspect.rs -nt "$BIN" ]]; then
  echo "== reconstruyendo arpia-inspect (debug) =="
  cargo build -p arpia-engine --bin arpia-inspect || exit 2
fi

# shellcheck source=/dev/null
source "${SMOKE_SCENARIOS:-scripts/smoke/scenarios.sh}"

JSONL=""
SELECTED=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --jsonl) JSONL="${2:-}"; [[ -n "$JSONL" ]] || { echo "--jsonl requiere ARCHIVO"; exit 2; }; shift 2 ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) SELECTED+=("$1"); shift ;;
  esac
done

# Guard: un nombre de escenario inexistente debe fallar ruidosamente,
# nunca terminar en "0 pasan, 0 fallan" con exit 0 (typos silenciosos).
if [[ ${#SELECTED[@]} -gt 0 ]]; then
  known=0
  for entry in "${SCENARIOS[@]}"; do
    IFS='|' read -r sname _ <<<"$entry"
    for s in "${SELECTED[@]}"; do
      [[ "$s" == "$sname" ]] && known=$((known + 1))
    done
  done
  if [[ $known -ne ${#SELECTED[@]} ]]; then
    echo "escenario(s) desconocido(s); disponibles:"
    for entry in "${SCENARIOS[@]}"; do
      IFS='|' read -r sname _ <<<"$entry"
      echo "  $sname"
    done
    exit 2
  fi
fi

selected() {
  [[ ${#SELECTED[@]} -eq 0 ]] && return 0
  local s
  for s in "${SELECTED[@]}"; do [[ "$s" == "$1" ]] && return 0; done
  return 1
}

pass=0
fail=0
FAILED=()
for entry in "${SCENARIOS[@]}"; do
  IFS='|' read -r name tmo cmd pats <<<"$entry"
  selected "$name" || continue
  t0=$SECONDS
  out="$(timeout "$tmo" bash -c "$cmd" 2>&1)"
  rc=$?
  dur=$((SECONDS - t0))
  missing=()
  if [[ -n "$pats" ]]; then
    IFS=';' read -ra patarr <<<"$pats"
    for p in "${patarr[@]}"; do
      [[ -n "$p" ]] && ! grep -Eq -- "$p" <<<"$out" && missing+=("$p")
    done
  fi
  if [[ $rc -eq 0 && ${#missing[@]} -eq 0 ]]; then
    echo "PASS $name (${dur}s)"
    pass=$((pass + 1))
    ok=true
  else
    echo "FAIL $name (${dur}s) rc=$rc"
    for m in "${missing[@]}"; do echo "     falta patron: $m"; done
    tail -5 <<<"$out" | sed 's/^/       | /'
    fail=$((fail + 1))
    FAILED+=("$name")
    ok=false
  fi
  if [[ -n "$JSONL" ]]; then
    python3 - "$JSONL" "$name" "$ok" "$dur" "${missing[*]:-}" <<'PY'
import json, sys, time
path, name, ok, dur, missing = sys.argv[1:6]
rec = {
    "ts_ms": int(time.time() * 1000),
    "cmd": "smoke",
    "payload": {
        "scenario": name,
        "pass": ok == "true",
        "duration_s": int(dur),
        "missing_patterns": [m for m in missing.split() if m],
    },
}
with open(path, "a") as f:
    f.write(json.dumps(rec, ensure_ascii=False) + "\n")
PY
  fi
done

echo "== smoke: $pass pasan, $fail fallan =="
if [[ $fail -gt 0 ]]; then
  echo "fallidos: ${FAILED[*]}"
  exit 1
fi
exit 0