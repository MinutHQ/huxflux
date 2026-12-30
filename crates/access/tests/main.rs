//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_client;
mod create_pairing_code;
mod pair_client;
mod remove_client;
mod support;
mod use_pairing_code;
