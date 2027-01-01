//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::unwrap_used,
    clippy::disallowed_methods,
    reason = "short tests, which should stop when they fail"
)]

mod programs;
mod source;
