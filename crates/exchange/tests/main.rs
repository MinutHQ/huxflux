//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod home;
mod home_data;
mod support;
