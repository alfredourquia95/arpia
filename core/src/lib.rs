//! Arpía domain layer (Fase 0).
//!
//! Pure Rust: no NSH, no Android, no IO. Everything enters through ports
//! (traits in [`ports`]) and leaves through [`events::DomainEvent`].
//! Infrastructure (`arpia-engine`) implements the ports; the NSH UI reads
//! projections of the events via its bridge and never touches the engine
//! directly (PLAN.md §2).

pub mod agent;
pub mod error;
pub mod events;
pub mod model;
pub mod path_resolver;
pub mod ports;
pub mod store;
