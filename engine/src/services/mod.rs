//! Domain services. Each turns validated requests into [`DomainEvent`]s.

pub mod diagnostics;
pub mod env;
pub mod proc_feed;
pub mod project;
pub mod terminal;
