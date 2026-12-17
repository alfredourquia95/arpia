//! Arpía engine (Fase 0): services, action registry and adapters.
//!
//! Never depends on NSH (PLAN.md §2): everything here runs headless in
//! `cargo test` and powers the `arpia-dev` CLI. Adapters implement the
//! ports of [`arpia_core::ports`]; fakes are the contract reference.

pub mod infra;
pub mod services;
