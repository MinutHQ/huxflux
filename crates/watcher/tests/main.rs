//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod files;
mod support;
mod tree;
