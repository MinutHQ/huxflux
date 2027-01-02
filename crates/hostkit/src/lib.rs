//! Tests that every connection to a code host has to pass.
#![expect(
    clippy::unwrap_used,
    clippy::missing_panics_doc,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a failed test should stop here"
)]

mod place;
pub mod suite;
mod suite_errors;
mod suite_merge;
mod suite_open;
mod world;

pub use place::{Fault, ME, Place, asked, author, check, comment, merge, pull, review};
pub use world::{MINUTE, Worker, World};
