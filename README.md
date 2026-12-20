# Arpia

An app written in Rust: its UI is `src/lib.rs`, and `nsh.json` names the root component (`"root": "App"`).

```sh
nsh run                      # this machine's backend; --target ios, android, web, macos, linux or windows
nsh check                    # cargo check of the crate, then type checks App.test.tsx
nsh test                     # cargo test, then App.test.tsx: the root tested from TypeScript, headless; --target to run it on a platform
nsh test nsh.json --trace    # headless: what the root mounts, and the time of each commit
nsh package --target web     # or ios, android, macos, linux, windows
```

`nsh run` and `nsh package` mount the root on every platform, the browser included, without QuickJS: the app is Rust
and native code from start to end (in the browser, with NSH's page script). Rust edits rebuild and restart the app.

```sh
cargo run
```

This starts the root directly on the machine's native desktop backend: GTK 4 on Linux, AppKit on macOS, Win32 on
Windows. Install the backend's development libraries before building.

The `nsh` commands build the app's runners from the NSH crates `Cargo.toml` depends on: crates.io's at the version of
the `nsh` you run (keep the `nsh-*` dependencies at that version when you upgrade `nsh`), or an NSH checkout's by path.

## Demo: el entorno Linux en la tablet

La pantalla principal (`src/lib.rs` + `src/spike.rs`) es el spike del entorno
uProot (PLAN.md §10, P1-U.4). El APK de CI lleva `libuproot.so` inyectado en
`lib/arm64-v8a/`; el rootfs Ubuntu y el CLI `nsh` se descargan bajo demanda a
`/data/data/com.alfredourquia95.arpia/arpia-env` (nunca van embebidos).

1. Instala el artifact `arpia-apk-arm64-v8a` del workflow (o un release firmado).
   Para Google Play está el artifact `arpia-aab-arm64-v8a` (AAB firmado, no
   instalable directamente). Ojo: desde el 2026-12-20 el application id es
   `com.alfredourquia95.arpia` — una instalación antigua con
   `com.example.arpia` es una app distinta (entorno que se re-descarga; la
   vieja se puede desinstalar).
2. Toca **Preparar entorno** — descarga Ubuntu Base 24.04.5 (~30 MB) y el CLI
   `nsh` v0.10.1 (~87 MB), verifica SHA-256 y extrae. El progreso aparece en vivo.
3. Toca **Probar contenedor** — dentro del guest: `/bin/sh` de Ubuntu (la prueba
   de glibc bajo uProot en dispositivo real) y un `nsh init spike-app --template rust`
   cuyo contrato de archivos se verifica en disco.

La última línea esperada es `✓✓ entorno confirmado: Ubuntu + nsh viven dentro de uProot`.
Cualquier `✗` trae el error verbatim — es la evidencia del spike, no un fallo silencioso.

## A title bar of your own

The window keeps the system's title bar. To draw your own in its place (the window's background up to its top edge,
your controls beside the window's), hide the system's and lay out a `title_bar()` row at the top: it moves the window
and keeps its content clear of the window controls where it meets them, so a bar over each pane of a split view only
steps aside on the pane at the window's edge.

```rust
use nsh_base::title_bar;
use nsh_core::{desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes}, prelude::*};

app_window()
    .id("main")
    .attributes(WindowAttributes {
        title_bar: Some(TitleBarOptions { style: TitleBarStyle::Hidden, ..Default::default() }),
        ..Default::default()
    })
    .content(|| {
        view().flex_1().child(
            title_bar().h(px(44.0)).child(view().px_3().child(text("Arpia"))),
        )
    })
```

Its own padding goes on a view inside it; see [TitleBar](https://nsh.dev/elements/title-bar).

## Adding a TSX entry

TSX screens can use the Rust components and modules, with hot reloading for the TSX. The crate's set,
`#[native_module("arpia/native")]` in `src/lib.rs`, already exports `App`. Add an `App.tsx`:

```tsx
import { mount } from "nsh";
import { App } from "arpia/native";

mount(App);
```

then run it with `nsh run App.tsx` (`tsconfig.json` is there for it and the test): a named TSX entry
runs on QuickJS, while `nsh run` alone keeps running the Rust root. The first `nsh build App.tsx` writes the TypeScript
declarations of `arpia/native` into `.nsh/types`. Register more with `registry.register::<…>()` (components),
`registry.module::<…>()` and `registry.class::<…>()`.

NSH-generated files stay in `.nsh/`: runner sources in `.nsh/rust/` and default packages in `.nsh/out/`.
Cargo keeps its normal `target/` directory and respects your existing `CARGO_TARGET_DIR`.

We recommend building with [huacnlee/cargo](https://github.com/huacnlee/cargo), the Cargo NSH is developed with: a
drop-in fork that builds each dependency once for all your projects and Git worktrees and keeps its build directory
under a size limit on its own, with nothing to configure. It builds under `~/.cargo/targets/` and still puts the
binaries in `target/`; it replaces `~/.cargo/bin/cargo`, and its README says how to put rustup's back.

```sh
curl -fsSL https://huacnlee.github.io/cargo/install.sh | sh     # Windows: irm https://huacnlee.github.io/cargo/install.ps1 | iex
```
