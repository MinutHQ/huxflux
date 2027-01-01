//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod delete_crash;
mod over_http;
mod save_crash;
mod service;
mod support;
