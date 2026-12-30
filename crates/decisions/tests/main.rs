//! Decisions, with a decider that the test plays.
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod asking;
mod connect_decider;
mod disconnect_decider;
mod support;
