//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::disallowed_methods, reason = "a failed test should stop here")]

mod diagnosis;
mod panics;
mod reports;
mod running;
mod support;
