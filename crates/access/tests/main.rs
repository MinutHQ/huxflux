//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_artifact_key;
mod add_client;
mod add_connection;
mod allow_connect;
mod ask_to_connect;
mod change_artifact_key;
mod change_connection;
mod create_pairing_code;
mod decline_connect;
mod end_connect_requests;
mod give_grant;
mod mute_connection;
mod pair_client;
mod remove_artifact_key;
mod remove_client;
mod remove_connection;
mod renew_tokens;
mod revoke_tokens;
mod support;
mod trade_grant;
mod upgraded_links;
mod use_pairing_code;
