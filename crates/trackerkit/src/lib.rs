//! A fake issue tracker, and tests that every connection to a real one has to pass.
#![expect(clippy::unwrap_used, clippy::missing_panics_doc, reason = "a failed test should stop here")]

mod fake_service;
pub mod suite;

pub use fake_service::{Answered, Asked, FakeService, Fault};
