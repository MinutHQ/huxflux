//! Keeps the example data, the example hub and the guide true.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod apps;
mod attention;
mod description;
mod editing;
mod guide;
mod program;
mod recording;
mod transcript;
mod updates;
