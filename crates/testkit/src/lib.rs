//! A temporary hub, a fake runner that talks to it over the real connection code, and shared test suites.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a failed test should stop here"
)]

mod api_client;
pub mod fake_agent;
mod fake_tools;
mod hub;
mod knock;
mod runner;
pub mod version_control;

pub use api_client::{Client, Events, Frame};
pub use hub::{Hub, hub};
pub use knock::Knock;
pub use runner::Runner;
