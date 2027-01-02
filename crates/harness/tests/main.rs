//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod archive;
mod ask;
mod commands;
mod conversations;
mod files;
mod installed;
mod session;
mod usage;

huxflux_testkit::fake_agent!();
