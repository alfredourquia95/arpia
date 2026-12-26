#!/usr/bin/env bash
# ¿Sigue haciendo falta el parche IME del terminal?  (deuda B.1 del BACKLOG.md)
#
# El bug (P1.5.9): al anotar en el terminal de NSH se veía "shSh" en vez de
# "sh" y el backspace no limpiaba. Vive como `patches/nsh-ime.patch` sobre el
# checkout vendor `nsh/`. AGENTS.md dice "quitar el parche solo cuando
# upstream arregle el bug IME" con un marker de verificación; este script es
# ese marker, ejecutable — deja de depender de que alguien se acuerde de
# diffeear `term/` a mano en cada bump (lo hice a mano para 0.11.1 y salió
# idéntico; automatizarlo evita que la próxima vez se pase por alto).
#
# Cómo lo decide: descarga el tarball del tag (el MISMO que baja el CI) y
# aplica el parche contra el árbol pristine.
#   • sale 0 → el parche aplica limpio → el código con el bug sigue ahí →
#              el parche hace falta.
#   • sale 2 → el parche NO aplica → upstream movió `term/` → tocar mirar si
#              ya lo arreglaron (y si sí, quitar el parche + el vendor).
#   • sale 3 → no se pudo decidir (sin red, tag inexistente): ni verde ni
#              rojo, mejor decirlo que fingir que pasó.
#
# Uso:   scripts/check-ime-patch.sh [vX.Y.Z]
#        Sin argumento usa la versión del toolchain
#        (engine/src/infra/toolchain.rs = fuente única de verdad).
# NO va en validate-fast.sh: necesita red, y el gate tiene que fallar barato.
set -uo pipefail
cd "$(dirname "$0")/.."
REPO="$PWD"   # raíz del repo: las rutas de abajo son relativas a aquí

PATCH="patches/nsh-ime.patch"
MARKER="Rewrite vs reset"   # contexto del parche; si desaparece, el bug cambió

if [[ ! -f "$PATCH" ]]; then
  echo "check-ime-patch: no existe $PATCH — ¿el parche ya se quitó?" >&2
  exit 3
fi

VERSION="${1:-}"
if [[ -z "$VERSION" ]]; then
  VERSION="v$(grep -oE 'NSH_CLI_VERSION: &str = "[0-9.]+"' \
    engine/src/infra/toolchain.rs | grep -oE '[0-9]+(\.[0-9]+)+')"
fi
if [[ -z "$VERSION" ]]; then
  echo "check-ime-patch: no pude leer la versión en toolchain.rs" >&2
  exit 3
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Versión que usa el toolchain: la comparación con el vendoriado solo tiene
# sentido contra ÉSA (el checkout nsh/ es de esa versión).
TOOLCHAIN_VERSION="v$(grep -oE 'NSH_CLI_VERSION: &str = "[0-9.]+"' \
  engine/src/infra/toolchain.rs | grep -oE '[0-9]+(\.[0-9]+)+')"

if [[ -n "${IME_PRISTINE:-}" ]]; then
  # Costura para probar el camino "upstream cambió term/" sin esperar a que
  # upstream lo cambie: IME_PRISTINE=<dir> es un árbol pristine ya extraído.
  ROOT="$IME_PRISTINE"
  echo "== check-ime-patch (árbol local $ROOT) =="
else
  URL="https://github.com/longbridge/nsh/archive/refs/tags/${VERSION}.tar.gz"
  echo "== check-ime-patch ${VERSION} =="
  if ! curl -fsSL "$URL" -o "$WORK/src.tar.gz"; then
    echo "SIN RED o tag inexistente ($URL) — no se puede decidir." >&2
    exit 3
  fi
  tar xzf "$WORK/src.tar.gz" -C "$WORK"
  ROOT="$WORK/nsh-${VERSION#v}"
  if [[ ! -d "$ROOT" ]]; then
    echo "SIN RED o estructura inesperada en el tarball — no se puede decidir." >&2
    exit 3
  fi
fi

if [[ ! -f "$ROOT/crates/nsh-base/src/term/mod.rs" ]]; then
  echo "upstream ya no tiene crates/nsh-base/src/term/mod.rs — revisar." >&2
  exit 2
fi

if patch -p1 --dry-run -d "$ROOT" -i "$REPO/$PATCH" >/dev/null 2>&1; then
  echo "el parche aplica limpio sobre $VERSION"
  if grep -q "$MARKER" "$REPO/$PATCH"; then
    echo "marker '$MARKER' presente en el parche"
  fi
  # Segunda señal (solo si el vendor está presente y pedimos LA versión del
  # toolchain: contra otro tag el archivo difiere por eso, no por divergencia).
  if [[ "$VERSION" != "$TOOLCHAIN_VERSION" ]]; then
    echo "(versión != toolchain ${TOOLCHAIN_VERSION}: se omite comparar con el vendoriado)"
  elif [[ -d nsh ]]; then
    mkdir -p "$WORK/crates/nsh-base/src/term"
    cp "$ROOT/crates/nsh-base/src/term/mod.rs" \
       "$WORK/crates/nsh-base/src/term/mod.rs"
    if patch -p1 -d "$WORK" -i "$REPO/$PATCH" >/dev/null 2>&1; then
      if diff -q "$WORK/crates/nsh-base/src/term/mod.rs" \
            nsh/crates/nsh-base/src/term/mod.rs >/dev/null 2>&1; then
        echo "y el resultado coincide con el archivo vendoriado que ya se validó"
      else
        echo "AVISO: el resultado difiere del vendoriado — el checkout y el"
        echo "       parche han divergido; regenerar nsh/ antes de fiarse."
      fi
    else
      echo "AVISO: el parche no pudo aplicarse en la copia de trabajo"
    fi
  else
    echo "(nsh/ no está en el árbol: se omite la comparación con el vendoriado)"
  fi
  echo "VEREDICTO: el parche HACE FALTA (el bug sigue en upstream)"
  exit 0
fi

echo "el parche NO aplica sobre $VERSION — upstream movió term/"
echo "VEREDICTO: investigar. Si ya arreglaron el bug IME, quitar el parche"
echo "           (y con él el checkout vendor + las deps por path) — B.1."
exit 2