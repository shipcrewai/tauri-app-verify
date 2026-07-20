//! Build orchestration for Mode A autonomous verification.
//!
//! The build pipeline is split into three layers:
//! - [`isolate`](crate::build::isolate): prepare a temporary copy of the target repo.
//! - [`deterministic`](crate::build::deterministic): detect the Tauri project layout,
//!   install the pinned Rust toolchain, install frontend dependencies, and run a locked
//!   `cargo build`.
//! - [`orchestrate`](crate::build::orchestrate): wire isolation, build, launch, capture,
//!   and self-verify into a single flow with guaranteed cleanup.

pub mod deterministic;
pub mod isolate;
pub mod orchestrate;
