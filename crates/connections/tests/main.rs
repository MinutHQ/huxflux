//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod a2a;
mod add_callback;
mod add_words;
mod answer;
mod ask;
mod callbacks;
mod happenings;
mod mcp;
mod mcp_events;
mod mcp_listen;
mod mcp_tasks;
mod oauth;
mod refresh;
mod remove_callback;
mod reply;
mod sdk;
mod stop_request;
mod subscribe;
mod support;
mod unsubscribe;
mod webhooks;
mod words;
