#!/usr/bin/env bash
# Gate pre-PR: comprueba en local lo mecánico del checklist antes de abrir o
# actualizar un PR.
#
#   1. rama propia (no main) y sin cambios de archivos trackeados sin commitear
#   2. rama al día con origin/main (gh 2.45 no tiene pr update-branch)
#   3. recordatorio (no bloqueante) si el diff no toca ledger ni TRABAJO.md
#   4. scripts/validate-fast.sh
#
# El APK de laboratorio lo construye el push de la rama (workflow); no hace
# falta abrir PR ni subir `build` en nsh.json: el CI fija versionName/build con
# el run number. Lo humano (revisión, prueba en tablet) sigue en la plantilla.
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

grep -q '^metrics/' <<<"$changed" || echo "pre-pr: recordatorio: el diff no toca metrics/ (¿falta la fila del ledger?)" >&2
grep -q '^TRABAJO\.md$' <<<"$changed" || echo "pre-pr: recordatorio: el diff no toca TRABAJO.md" >&2

echo "pre-pr: rama '$branch' al día con main ($(wc -l <<<"$changed") archivos); corriendo validate-fast…"
if ! bash scripts/validate-fast.sh; then
  fail "scripts/validate-fast.sh falló"
fi
echo "pre-pr: OK — lista para abrir/actualizar el PR"
