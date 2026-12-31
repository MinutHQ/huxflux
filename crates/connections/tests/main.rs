//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod add_words;
mod answer;
mod ask;
mod mcp;
mod mcp_events;
mod mcp_tasks;
mod refresh;
mod sdk;
mod stop_request;
mod support;
