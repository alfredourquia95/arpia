#!/usr/bin/env bash
# El agente embebido (engine/assets/arpia-agent-aarch64, include_bytes! en
# engine/src/infra/agent_asset.rs) es el binario que corre en el guest: si
# agent/ o core/ cambian y el asset no se regenera, la tablet ejecuta el
# agente viejo (P1.4.3: no mandaba /proc/meminfo y la memoria del guest
# quedaba «sin lectura» aunque la UI estuviera bien). Gate sin red.
#
# Rojo si:
#   - el último commit que tocó agent/ o core/ es más nuevo que el último
#     que tocó el asset, o
#   - hay cambios sin commitear en agent/ o core/ sin regenerar el asset.
# Remedio: bash scripts/build-agent-asset.sh
set -euo pipefail
cd "$(dirname "$0")/.."

ASSET="engine/assets/arpia-agent-aarch64"

last_code="$(git rev-list -n 1 HEAD -- agent/ core/ 2>/dev/null || true)"
last_asset="$(git rev-list -n 1 HEAD -- "$ASSET" 2>/dev/null || true)"

if [ -n "$last_code" ] && [ -n "$last_asset" ] && [ "$last_code" != "$last_asset" ] \
   && git merge-base --is-ancestor "$last_asset" "$last_code"; then
  echo "FALLO: $ASSET quedó viejo: agent/ o core/ tienen commits más nuevos." >&2
  echo "  Regenera con: bash scripts/build-agent-asset.sh" >&2
  exit 1
fi

if [ -n "$(git status --porcelain -- agent/ core/)" ] \
   && [ -z "$(git status --porcelain -- "$ASSET")" ]; then
  echo "FALLO: hay cambios sin commitear en agent/ o core/ y $ASSET no se regeneró." >&2
  echo "  Regenera con: bash scripts/build-agent-asset.sh" >&2
  exit 1
fi

echo "OK: $ASSET al día con agent/ y core/"
