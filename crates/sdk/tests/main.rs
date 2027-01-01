//! What the SDK does when a hub, the network or the disk misbehaves. `example` has tests with a real hub.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "a failed test should stop here, and tests can wait for the disk"
)]

mod commands;
mod copies;
mod editing;
mod files;
mod following;
mod freshness;
mod page;
mod states;
mod support;
