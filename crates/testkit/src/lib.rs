//! A temporary hub, a fake runner that talks to it over the real connection code, and shared test suites.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a failed test should stop here"
)]

pub mod fake_agent;
mod hub;
mod runner;
pub mod version_control;

pub use hub::{Hub, hub};
pub use runner::Runner;
