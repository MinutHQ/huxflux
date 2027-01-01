//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::expect_used, clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod accounts;
mod add_account;
mod add_machine;
mod broken_connections;
mod connect;
mod disconnect;
mod hide_browser_warning;
mod live;
mod offer_harnesses;
mod pair_machine;
mod put_to_sleep;
mod receive_events;
mod remove_account;
mod remove_machine;
mod rename_account;
mod rename_machine;
mod save_access;
mod save_harnesses;
mod send_command;
mod set_default_account;
mod support;
mod withdraw_command;
