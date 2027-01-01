//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod agents;
mod data_tool;
mod disconnect_server;
mod finish_push;
mod home;
mod home_agents;
mod home_answers;
mod home_comments;
mod home_data;
mod home_errors;
mod home_keys;
mod keep_version;
mod lose_home;
mod page_data;
mod plan_push;
mod save_server;
mod sign_in;
mod support;
mod there;
