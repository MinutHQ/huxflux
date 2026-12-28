//! A temporary hub and a fake runner that talks to it over the real connection code.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a failed test should stop here"
)]

mod hub;
mod runner;

pub use hub::{Hub, hub};
pub use runner::Runner;
