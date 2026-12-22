#!/usr/bin/env bash
# Regenera engine/assets/arpia-agent-aarch64 (static-pie, NEEDED=0, stripped).
#
# El asset es lo que la app materializa en el store del guest
# (engine/src/infra/agent_asset.rs, include_bytes!) y lo que los
# subcomandos daemon/kill-lab/watch de arpia-inspect ejecutan vía
# ensure_agent_binary. Sin este rebuild el agente embebido queda viejo y
# los cambios de agent/ NO se ven ni en el tool ni en la tablet.
#
# Receta documentada (commit cf96c02 + TRABAJO.md): build estático con
# crt-static (el toolchain aarch64 enlace PIE de default → static-pie,
# NEEDED=0); el strip elimina símbolos; estático porque el rootfs mínimo
# del guest no garantiza loader/libgcc (dinámicos bajo uProot anidado
# abortan, P1.4.0).
#
# Uso: bash scripts/build-agent-asset.sh
# (nativo en aarch64; en otra arquitectura, cross-build con el mismo
#  triple y RUSTFLAGS).
set -euo pipefail
cd "$(dirname "$0")/.."

TARGET_TRIPLE="aarch64-unknown-linux-gnu"
OUT="engine/assets/arpia-agent-aarch64"

RUSTFLAGS="-C target-feature=+crt-static" \
  cargo build -p arpia-agent --release --target "$TARGET_TRIPLE"

BIN="target/$TARGET_TRIPLE/release/arpia-agent"
strip "$BIN"
cp "$BIN" "$OUT"

# Verificación obligatoria: static-pie. Un binario dinámico bajo uProot
# anidado aborta (hallazgo P1.4.0) y el guest corre sin dependencias.
DESCR="$(file -b "$OUT")"
echo "$DESCR"
case "$DESCR" in
  *static-pie*)
    echo "OK: asset regenerado ($OUT, $(du -h "$OUT" | cut -f1))"
    ;;
  *)
    echo "FALLO: el asset no es static-pie: $DESCR" >&2
    exit 1
    ;;
esac