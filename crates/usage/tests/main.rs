//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod accounts;
mod costs;
mod recent;
mod support;
mod tokens;
mod upgrade;
