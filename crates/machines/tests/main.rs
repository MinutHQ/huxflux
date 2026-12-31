//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::expect_used, clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_machine;
mod broken_connections;
mod connect;
mod disconnect;
mod live;
mod offer_harnesses;
mod pair_machine;
mod put_to_sleep;
mod receive_events;
mod remove_machine;
mod save_harnesses;
mod save_isolation;
mod send_command;
mod support;
mod withdraw_command;
