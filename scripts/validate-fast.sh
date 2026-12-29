#!/usr/bin/env bash
# Gate pre-push (PLAN.md §6, plantilla de qrush-ide scripts/validate-fast.sh).
# Rápido y local: el CI solo compila y empaqueta el APK firmado.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== mapa =="
# MAPA.md es navegación viva: un mapa que apunta a archivos que ya no existen
# engaña más que no tener mapa. No compila nada → va primero, falla barato.
python3 scripts/check-map-paths.py

echo "== nsh version =="
# Las 5 superficies de NSH se copian a mano en cada bump; el check las cruza
# (sin red) para que un olvido falle aquí y no en el CI ~10 min después.
bash scripts/check-nsh-version.sh

if [[ ! -f nsh/crates/nsh-base/src/term/mod.rs ]]; then
  echo "validate-fast: falta el checkout nsh/ — corre: bash scripts/fetch-nsh.sh" >&2
  exit 2
fi

echo "== agent asset =="
# El agente va embebido con include_bytes!: si agent/ o core/ cambian y el
# asset no se regenera, la tablet corre el agente anterior (P1.4.3: memoria
# del guest sin lectura). Falla barato y dice el remedio.
bash scripts/check-agent-asset.sh

echo "== fmt =="
# -p explícito, no --all: --all desciende a las deps por path de nsh/
# (checkout upstream de nsh, formateado con nightly rustfmt) y el fmt
# estable lo marca. Solo se formatea lo nuestro: app + core + engine +
# agent. (P1.5.9b, 2026-12-25.)
cargo fmt -p nsh-app-arpia -p arpia-core -p arpia-engine -p arpia-agent --check

echo "== clippy =="
# clippy --all-targets ya compila y chequea todo: no repetir cargo check.
cargo clippy --workspace --all-targets -- -D warnings

echo "== tests / snapshots =="
if command -v cargo-insta >/dev/null 2>&1; then
  cargo insta test --workspace
else
  echo "(cargo-insta no instalado; tests legos + snapshots con INSTA_UPDATE=no)"
  INSTA_UPDATE=no cargo test -p arpia-core -p arpia-engine
fi
# Tests headless del panel (selección de sección, filtro/orden, señales, error
# del feed). Pedido explícito del socio (2026-12-29); usan nsh-testing sin
# ventana ni guest real.
cargo test -p nsh-app-arpia --lib

echo "OK: gate rápido superado"
