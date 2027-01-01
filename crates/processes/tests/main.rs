//! One test program for the whole crate: linking many takes longer than running them.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod cost;
mod finding;
#[cfg(target_os = "linux")]
mod limited;
#[cfg(target_os = "macos")]
mod mac;
mod stopping;
mod support;
