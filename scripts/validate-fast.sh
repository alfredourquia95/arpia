#!/usr/bin/env bash
# Gate pre-push (PLAN.md §6, plantilla de qrush-ide scripts/validate-fast.sh).
# Rápido y local: el CI solo compila y empaqueta el APK firmado.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== fmt =="
# -p explícito, no --all: --all desciende a las deps por path de nsh/
# (checkout upstream de nsh, formateado con nightly rustfmt) y el fmt
# estable lo marca. Solo se formatea lo nuestro: app + core + engine +
# agent. (P1.5.9b, 2026-12-25.)
cargo fmt -p nsh-app-arpia -p arpia-core -p arpia-engine -p arpia-agent --check

echo "== clippy =="
cargo clippy --workspace --all-targets -- -D warnings

echo "== check =="
cargo check --workspace --all-targets

echo "== tests (legos: core + engine) =="
cargo test -p arpia-core -p arpia-engine

echo "== snapshots =="
if command -v cargo-insta >/dev/null 2>&1; then
  cargo insta test --workspace
else
  echo "(cargo-insta no instalado; usa 'INSTA_UPDATE=no cargo test -p arpia-core')"
  INSTA_UPDATE=no cargo test -p arpia-core
fi

echo "OK: gate rápido superado"