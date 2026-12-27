#!/usr/bin/env bash
# Gate pre-PR: comprueba en local lo mecánico del checklist antes de abrir o
# actualizar un PR.
#
#   1. rama propia (no main) y sin cambios de archivos trackeados sin commitear
#   2. rama al día con origin/main (una rama detrás de main pagó +13 min de CI)
#   3. si el diff toca código del app: nsh.json build > origin/main
#   4. recordatorio (no bloqueante) si el diff no toca ledger ni TRABAJO.md
#   5. scripts/validate-fast.sh
#
# Lo humano (revisión, prueba en tablet) sigue en la plantilla del PR.
#
# Uso: scripts/pre-pr.sh
set -uo pipefail
cd "$(dirname "$0")/.."

fail() { echo "pre-pr: $*" >&2; exit 1; }

branch="$(git rev-parse --abbrev-ref HEAD)"
[[ "$branch" != "main" ]] || fail "estás en main; crea una rama por entregable"
[[ "$branch" != "HEAD" ]] || fail "HEAD desacoplado; crea una rama por entregable"
{ git diff --quiet && git diff --cached --quiet; } || fail "hay cambios sin commitear; commitea antes de abrir el PR"

if ! git fetch --quiet origin main 2>/dev/null; then
  echo "pre-pr: aviso: no pude hacer fetch de origin/main; comparo contra el origin/main local" >&2
fi
git rev-parse --verify --quiet origin/main >/dev/null || fail "no existe origin/main"
git merge-base --is-ancestor origin/main HEAD \
  || fail "rama detrás de main: git fetch origin main && git rebase origin/main (gh 2.45 no tiene pr update-branch)"

changed="$(git diff --name-only origin/main...HEAD)"
[[ -n "$changed" ]] || fail "el PR no tiene cambios respecto a main"

if grep -qE '^(src/|core/|engine/|agent/|recursos/|patches/|Cargo\.toml$|Cargo\.lock$|nsh\.json$|theme\.json$)' <<<"$changed"; then
  head_build="$(grep -oE '"build": *[0-9]+' nsh.json | grep -oE '[0-9]+' | head -1)"
  main_build="$(git show origin/main:nsh.json 2>/dev/null | grep -oE '"build": *[0-9]+' | grep -oE '[0-9]+' | head -1)"
  if [[ -n "$main_build" ]] && (( ${head_build:-0} <= main_build )); then
    fail "el PR toca código del app y nsh.json build=$head_build no supera main ($main_build): súbelo +1"
  fi
  echo "pre-pr: build $main_build -> $head_build (código del app tocado)"
fi

grep -q '^metrics/' <<<"$changed" || echo "pre-pr: recordatorio: el diff no toca metrics/ (¿falta la fila del ledger?)" >&2
grep -q '^TRABAJO\.md$' <<<"$changed" || echo "pre-pr: recordatorio: el diff no toca TRABAJO.md" >&2

echo "pre-pr: rama '$branch' al día con main ($(wc -l <<<"$changed") archivos); corriendo validate-fast…"
if ! bash scripts/validate-fast.sh; then
  fail "scripts/validate-fast.sh falló"
fi
echo "pre-pr: OK — lista para abrir/actualizar el PR"
