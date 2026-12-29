#!/usr/bin/env bash
# Materializa el checkout vendor `nsh/` de forma reproducible y sin pasos a
# mano: baja el tarball del tag fijado en el workflow, verifica su SHA-256,
# aplica `patches/nsh-ime.patch` y comprueba el marker del arreglo.
#
# Idempotente si el destino ya es esa versión con el parche aplicado. Si el
# destino existe pero no coincide, falla en vez de sobrescribir trabajo ajeno.
#
# Uso: bash scripts/fetch-nsh.sh [destino]   (destino por defecto: nsh/)
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
TARGET="${1:-$ROOT/nsh}"
WF="$ROOT/.github/workflows/build-android.yml"

# Un solo pin: NSH_VERSION/NSH_SRC_SHA256 del workflow (check-nsh-version.sh
# verifica que estén coherentes con toolchain.rs y Cargo.toml). CI los pasa
# por entorno; en local se leen del workflow.
VERSION="${NSH_VERSION:-$(grep -oE '^[[:space:]]*NSH_VERSION: *"[^"]+"' "$WF" \
  | head -1 | sed -E 's/.*"([^"]+)"/\1/')}"
SHA="${NSH_SRC_SHA256:-$(grep -oE 'NSH_SRC_SHA256: *"[0-9a-f]{64}"' "$WF" \
  | head -1 | grep -oE '[0-9a-f]{64}')}"
if [[ -z "$VERSION" || -z "$SHA" ]]; then
  echo "fetch-nsh: no pude leer NSH_VERSION/NSH_SRC_SHA256 de $WF" >&2
  exit 2
fi
PATCH="$ROOT/patches/nsh-ime.patch"
MARKER="Rewrite vs reset"
if [[ ! -f "$PATCH" ]]; then
  echo "fetch-nsh: falta $PATCH" >&2
  exit 2
fi

if [[ -f "$TARGET/Cargo.toml" ]]; then
  local_ver="$(awk '/^\[workspace.package\]/ { f=1; next } f && /^version *=/ { gsub(/[^0-9.]/, ""); print; exit }' "$TARGET/Cargo.toml" 2>/dev/null || true)"
  if [[ "$local_ver" == "$VERSION" ]] && grep -q "$MARKER" "$TARGET/crates/nsh-base/src/term/mod.rs" 2>/dev/null; then
    echo "fetch-nsh: nsh $VERSION ya está en $TARGET (parche IME presente)"
    exit 0
  fi
  echo "fetch-nsh: $TARGET existe pero no es nsh $VERSION con el parche IME." >&2
  echo "           Borra/renombra ese directorio o pasa otro destino." >&2
  exit 1
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
URL="https://github.com/longbridge/nsh/archive/refs/tags/v${VERSION}.tar.gz"
echo "fetch-nsh: descargando v${VERSION} ($URL)"
curl -fsSL --retry 3 --connect-timeout 30 --max-time 300 -o "$WORK/src.tar.gz" "$URL"
echo "${SHA}  $WORK/src.tar.gz" | sha256sum -c -
tar xzf "$WORK/src.tar.gz" -C "$WORK"
SRC="$WORK/nsh-${VERSION}"
if [[ ! -d "$SRC" ]]; then
  echo "fetch-nsh: estructura inesperada en el tarball (no existe nsh-${VERSION})" >&2
  exit 2
fi
patch -p1 -d "$SRC" < "$PATCH"
grep -q "$MARKER" "$SRC/crates/nsh-base/src/term/mod.rs"
mkdir -p "$(dirname "$TARGET")"
mv "$SRC" "$TARGET"
echo "fetch-nsh: nsh $VERSION listo en $TARGET con el parche IME"
