#!/usr/bin/env bash
# Verifica que la versión de NSH esté coherente en todas sus superficies.
#
# Fuente única de verdad: NSH_CLI_VERSION en engine/src/infra/toolchain.rs.
# Superficies que se copian a mano al hacer bump:
#   - Cargo.toml (deps nsh-* = { version, path })
#   - Cargo.lock (versión registrada de esas mismas deps)
#   - toolchain.rs (URLs del release del CLI del guest)
#   - .github/workflows/build-android.yml (env NSH_VERSION + pins SHA-256)
#   - nsh/ local (checkout gitignored), si existe
#
# Por qué existe: AGENTS.md decía "son 5 superficies" y el bump es manual; un
# olvido no rompe el gate local, rompe el CI ~10 min después. Mismo remedio
# que check-map-paths.py: la disciplina se sostiene con un check.
#
# Uso: scripts/check-nsh-version.sh   (0 = coherente, 1 = mismatch, 2 = no se pudo leer)
# Gate: lo llama scripts/validate-fast.sh (sin red).
set -uo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { echo "check-nsh-version: $*" >&2; fail=1; }

VERSION="$(grep -oE 'NSH_CLI_VERSION: &str = "[0-9]+(\.[0-9]+)+"' \
  engine/src/infra/toolchain.rs | grep -oE '[0-9]+(\.[0-9]+)+')"
if [[ -z "$VERSION" ]]; then
  echo "check-nsh-version: no pude leer NSH_CLI_VERSION en engine/src/infra/toolchain.rs" >&2
  exit 2
fi

# 1. Cargo.toml + Cargo.lock: cada dep nsh-* declara la misma versión.
mapfile -t deps < <(grep -E '^nsh-[a-z0-9-]+ *=' Cargo.toml)
if [[ ${#deps[@]} -eq 0 ]]; then
  echo "check-nsh-version: no encontré deps nsh-* en Cargo.toml" >&2
  exit 2
fi
for line in "${deps[@]}"; do
  dep="${line%% *}"
  ver="$(grep -oE 'version *= *"[^"]+"' <<<"$line" | head -1 | sed -E 's/.*"([^"]+)"/\1/')"
  if [[ -z "$ver" ]]; then
    err "Cargo.toml: $dep no declara version"
    continue
  fi
  [[ "$ver" == "$VERSION" ]] || err "Cargo.toml: $dep = $ver (esperado $VERSION)"
  lock_ver="$(awk -v n="$dep" '
    $0 == "name = \"" n "\"" { getline; if ($0 ~ /^version = "/) { gsub(/^version = "/, ""); gsub(/"$/, ""); print; exit } }
  ' Cargo.lock)"
  if [[ -z "$lock_ver" ]]; then
    err "Cargo.lock: no encontré la entrada de $dep"
  elif [[ "$lock_ver" != "$VERSION" ]]; then
    err "Cargo.lock: $dep = $lock_ver (esperado $VERSION)"
  fi
done

# 2. toolchain.rs: todas las URLs de release apuntan a v$VERSION.
urls="$(grep -oE 'releases/download/v[0-9]+(\.[0-9]+)+/' engine/src/infra/toolchain.rs | sort -u)"
if [[ -z "$urls" ]]; then
  err "toolchain.rs: no encontré URLs de release"
fi
while IFS= read -r u; do
  [[ -n "$u" && "$u" != "releases/download/v$VERSION/" ]] && err "toolchain.rs: URL apunta a $u (esperado v$VERSION)"
done <<<"$urls"

# 3. Workflow: pin único NSH_VERSION + hash x86_64 igual al de toolchain.rs.
WF=".github/workflows/build-android.yml"
mapfile -t wf_vers < <(grep -oE '^[[:space:]]*NSH_VERSION: *"[^"]+"' "$WF" | sed -E 's/.*"([^"]+)"/\1/')
if [[ ${#wf_vers[@]} -ne 1 ]]; then
  err "$WF: se esperaba exactamente 1 pin NSH_VERSION (encontrados ${#wf_vers[@]})"
elif [[ "${wf_vers[0]}" != "$VERSION" ]]; then
  err "$WF: NSH_VERSION = ${wf_vers[0]} (esperado $VERSION)"
fi

rust_x86="$(grep -A1 'pub const NSH_LINUX_X86_64_SHA256' engine/src/infra/toolchain.rs | grep -oE '[0-9a-f]{64}' | head -1)"
wf_x86="$(grep -oE 'NSH_X86_64_SHA256: *"[0-9a-f]{64}"' "$WF" | grep -oE '[0-9a-f]{64}' | head -1)"
if [[ -z "$wf_x86" ]]; then
  err "$WF: falta NSH_X86_64_SHA256"
elif [[ "$wf_x86" != "$rust_x86" ]]; then
  err "$WF: NSH_X86_64_SHA256 no coincide con toolchain.rs"
fi
grep -qE 'NSH_SRC_SHA256: *"[0-9a-f]{64}"' "$WF" || err "$WF: falta NSH_SRC_SHA256"

# 4. Checkout local nsh/ (gitignored): si existe, su workspace debe ser el mismo.
if [[ -f nsh/Cargo.toml ]]; then
  local_ver="$(awk '/^\[workspace.package\]/ { f=1; next } f && /^version *=/ { gsub(/[^0-9.]/, ""); print; exit }' nsh/Cargo.toml)"
  [[ "$local_ver" == "$VERSION" ]] || err "nsh/Cargo.toml: versión local $local_ver (esperado $VERSION)"
fi

if (( fail )); then
  echo "check-nsh-version: FAIL — la versión de NSH está descoherente (ver arriba)" >&2
  exit 1
fi
echo "check-nsh-version: OK (nsh $VERSION coherente: ${#deps[@]} deps Cargo.toml/Cargo.lock, URLs toolchain, workflow$([[ -f nsh/Cargo.toml ]] && echo ', nsh/ local'))"
