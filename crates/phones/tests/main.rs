//! Real hubs and encryption against an Apple and a Google on this computer. The real ones are never contacted.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failed test should stop here")]

mod apple;
mod google;
mod hubs;
mod phones;
mod program;
mod support;
