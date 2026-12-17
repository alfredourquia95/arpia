//! Adapters implementing [`arpia_core::ports`]: the host process, the
//! fakes (contract reference) and the uProot scaffold (Fase 2 adds the
//! real uProot exec; the embedded-binary pattern follows qrush-ide
//! `qrush-infra-container`).

pub mod fake;
pub mod layout;
pub mod process;
pub mod uproot;
