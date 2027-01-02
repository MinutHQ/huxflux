//! What Docker is told, with a small program in its place. Whether the limits hold is tested with the real one, in the
//! `cli` crate.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod docker;
