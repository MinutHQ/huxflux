//! One test program for the whole crate: linking many takes longer than running them.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a failed test should stop here"
)]

mod add_bots;
mod agree;
mod end_link;
mod keep_up;
mod messages;
mod support;
