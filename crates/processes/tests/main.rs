//! One test program for the whole crate: linking many takes longer than running them.
#![cfg(target_os = "linux")]
#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod cost;
mod finding;
mod stopping;
mod support;
