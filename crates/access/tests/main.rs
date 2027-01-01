//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_artifact_key;
mod add_bot;
mod add_client;
mod add_connection;
mod add_link;
mod change_artifact_key;
mod change_connection;
mod change_writers;
mod create_pairing_code;
mod drop_unlisted;
mod mute_connection;
mod pair_client;
mod remove_artifact_key;
mod remove_client;
mod remove_connection;
mod remove_link;
mod support;
mod use_pairing_code;
