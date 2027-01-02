//! One test program for the whole crate: linking many takes longer than running them.
//! Nothing here reaches GitHub. Requests go to a server on this computer.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod changes;
mod day;
mod details;
mod errors;
mod faults;
mod merging;
mod pages;
#[cfg(unix)]
mod program;
mod suite;
mod support;
