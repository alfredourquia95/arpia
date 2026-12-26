#!/usr/bin/env python3
"""Verifica que MAPA.md no apunte a rutas que ya no existen.

Por qué existe: MAPA.md se mantiene por disciplina (ítem del checklist del
PR), y un mapa obsoleto engaña más que no tener mapa — un agente o una
persona toca el archivo equivocado y "confía" en el mapa. Este check convierte
esa disciplina en algo medible, que es la regla del repo: lo que no se midió,
no existe.

Qué comprueba (y qué no):
  SÍ  — que cada ruta citada en MAPA.md exista en el árbol de trabajo.
  NO  — que el mapa esté completo (archivo nuevo sin mención) ni que una ruta
        señalada como `src/foo.rs` haya movido a `engine/src/foo.rs`: eso se
        detecta leyendo el mapa, no con un exists().

Reglas de resolución:
  1. Token cuyo primer segmento es una entrada de la raíz del repo
     (`src/…`, `engine/src/…`, `Cargo.toml`, …) → se comprueba tal cual.
  2. Token sin prefijo conocido (`main.rs`, `services/proc_feed.rs`, `ui/`)
     → basta con que ALGÚN archivo del repo termine por ese sufijo de ruta.
     Es a propósito laxa: el mapa lista `proc_feed.rs` bajo la sección
     `engine/` sin escribir el `src/` intermedio, y esa convención vale más
     que la exactitud.
  3. Se ignoran placeholders (`<…>`, `*`, `{…}`), tokens con espacios, URLs,
     extensiones binarias (`.so`) y todo lo que vive bajo `nsh/` (checkout
     vendor gitignored: no existe en un clon nuevo y no es nuestro).

Uso:  scripts/check-map-paths.py     (sale 0 si todo resuelve, 1 si falta algo)
Gate: lo llama scripts/validate-fast.sh.
"""

from __future__ import annotations

import os
import re
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MAPA = os.path.join(REPO, "MAPA.md")

# Directorios que nunca se recorren: el vendor de nsh (gitignored, ~miles de
# archivos ajenos), el target de cargo y la base de datos de git.
SKIP_DIRS = {"nsh", "target", ".git"}

# Extensiones que representan un archivo fuente/config del repo. Se excluyen a
# propósito las binarias (`libuproot.so` aparece en el mapa pero vive dentro
# del APK, no en el árbol).
TEXT_EXT = {
    ".rs", ".sh", ".md", ".json", ".jsonl", ".yml", ".yaml",
    ".toml", ".patch", ".txt", ".py",
}

# Un token entre backticks que parece ruta: sin espacios, sin placeholders.
TOKEN_RE = re.compile(r"`([^`\s<>{}*]+)`")


def repo_paths() -> tuple[set[str], set[str]]:
    """Devuelve (archivos, directorios) como rutas relativas a la raíz."""
    files: set[str] = set()
    dirs: set[str] = set()
    for root, dirnames, filenames in os.walk(REPO):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        rel_root = os.path.relpath(root, REPO)
        for name in dirnames:
            dirs.add(name if rel_root == "." else f"{rel_root}/{name}")
        for name in filenames:
            rel = name if rel_root == "." else f"{rel_root}/{name}"
            files.add(rel)
    return files, dirs


# Tokens que el mapa cita de memoria pero no son archivos del repo: los
# artefactos que genera el programa en tiempo de ejecución. Van explícitos
# para que la lista sea revisable en vez de un "algún día lo arreglamos".
NOT_REPO_FILES = {"manifest.json"}


def looks_like_path(token: str) -> bool:
    """Filtra ruido: crates, números de fase, secciones, nombres con espacio."""
    if token.startswith(("http://", "https://", "--", "-")):
        return False
    if not any(token.endswith(ext) for ext in TEXT_EXT) and not token.endswith("/"):
        return False
    return True


def resolves(token: str, top_level: set[str], files: set[str], dirs: set[str]) -> bool:
    """True si el token encuentra algo en el árbol."""
    is_dir = token.endswith("/")
    clean = token.rstrip("/")
    pool = dirs if is_dir else files

    # Regla 1: ruta relativa a la raíz del repo.
    first = clean.split("/", 1)[0]
    if first in top_level:
        return clean in pool

    # Regla 2: alguna ruta del repo termina por este sufijo.
    return any(p == clean or p.endswith("/" + clean) for p in pool)


def main() -> int:
    if not os.path.exists(MAPA):
        print(f"check-map-paths: no existe {MAPA}", file=sys.stderr)
        return 1

    files, dirs = repo_paths()
    top_level = {p.split("/", 1)[0] for p in files} | {p.split("/", 1)[0] for p in dirs}

    missing: list[tuple[int, str]] = []
    checked = 0
    with open(MAPA, encoding="utf-8") as fh:
        for lineno, line in enumerate(fh, start=1):
            for token in TOKEN_RE.findall(line):
                if not looks_like_path(token):
                    continue
                if token.startswith("nsh/"):  # vendor gitignored
                    continue
                if token in NOT_REPO_FILES:  # artefacto de runtime, no del repo
                    continue
                # ".jsonl" suelto (una extensión citada en prosa) no es una
                # ruta; ".github/…" sí, porque .github está en la raíz.
                if token.startswith(".") and token.split("/", 1)[0] not in top_level:
                    continue
                checked += 1
                if not resolves(token, top_level, files, dirs):
                    missing.append((lineno, token))

    if missing:
        print(f"check-map-paths: {len(missing)} ruta(s) de MAPA.md no existen:")
        for lineno, token in missing:
            print(f"  MAPA.md:{lineno}  {token}")
        print("\nEl mapa manda: corrige la ruta o la fila del mapa.")
        return 1

    print(f"OK: MAPA.md — {checked} rutas verificadas, 0 faltantes")
    return 0


if __name__ == "__main__":
    sys.exit(main())