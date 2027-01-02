//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::panic,
    reason = "a failed test should stop here"
)]

mod change_document;
mod forget_document;
mod join_document;
mod merge_version;
mod open_document;
mod open_page;
mod over_http;
mod restart_document;
mod save_document;
mod support;
mod together;
