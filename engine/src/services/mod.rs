//! Domain services. Each turns validated requests into [`DomainEvent`]s.

pub mod clock;
pub mod diagnostics;
pub mod env;
mod host_android;
pub mod host_probe;
pub mod net_probe;
pub mod panel_events;
pub mod panel_monitor;
pub mod panel_report;
pub mod proc_feed;
pub mod process_view;
pub mod project;
pub mod resource_history;
pub mod terminal;
