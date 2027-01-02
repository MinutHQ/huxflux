//! Where tasks end up, with a decider that the test plays.
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod choosing;
mod service;
mod support;
