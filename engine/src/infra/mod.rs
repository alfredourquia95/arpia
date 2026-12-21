//! Adapters implementing [`arpia_core::ports`]: the host process, the
//! fakes (contract reference), the on-demand Ubuntu rootfs bootstrap and
//! the uProot scaffold (the real uProot exec lands in P1-U.2; the
//! embedded-binary pattern follows qrush-ide `qrush-infra-container`).

pub mod agent;
pub mod agent_asset;
pub mod container;
pub mod distro;
pub mod fake;
pub mod fetch;
pub mod layout;
pub mod pipe;
pub mod process;
pub mod pty;
pub mod store_layout;
pub mod toolchain;
pub mod uproot;
