//! A relay on a free port, with test programs as apps and hubs.
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod door;
mod load;
mod program;
mod relay;
mod sign_in;
mod support;
