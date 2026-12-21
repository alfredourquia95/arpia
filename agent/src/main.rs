//! Entry point delgado del daemon guest `arpia-agent` (P1.3a): toda la lógica
//! vive en la lib ([`arpia_agent::run`], rust-skills `proj-lib-main-split`).
//!
//! # Buffering de stdout (verificación §11.8.3)
//!
//! Bajo pipes, el stdout del guest es de **buffer completo** (no línea): sin
//! flush explícito, los frames quedarían atrapados en el buffer hasta llenarlo
//! o morir el proceso. La garantía la da el doble:
//!
//! 1. [`arpia_core::agent::write_frame`] hace `flush()` después de cada
//!    mensaje —verificado en su fuente—, y es el único camino de escritura de
//!    la lib (hilo escritor único).
//! 2. Este `main` envuelve stdout en [`std::io::BufWriter`]: agrupa
//!    header+payload en menos syscalls y su flush final (tras `run`) es
//!    redundante con (1) pero barato como red de seguridad.
//!
//! Se usa [`std::io::Stdout`] (no `StdoutLock`): `StdoutLock` no es `Send`
//! (su guard de reentrancia) y la lib exige `W: Send` porque el writer único
//! vive en su propio hilo scoped. Con un solo escritor, el lock global de
//! `Stdout` no aporta nada: `Stdout` ya serializa internamente.
//!
//! Exit codes: `0` en todo cierre limpio (`shutdown`, EOF, EPIPE); `1` solo
//! ante un error de IO irrecuperable de stdin, con diagnóstico mínimo por
//! stderr (stdout es el protocolo: nunca se escribe log allí).

use std::io::{self, BufWriter, Write};

fn main() {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = BufWriter::new(io::stdout());

    let result = arpia_agent::run(&mut input, &mut output);

    // Flush de seguridad final (el framing ya flush-ea por frame).
    let _ = output.flush();

    if let Err(err) = result {
        // Único diagnostics del binario: stderr, mínimo (ver doc).
        eprintln!("arpia-agent: io error fatal: {err}");
        std::process::exit(1);
    }
}
