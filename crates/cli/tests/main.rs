//! One test program for the whole crate: linking many takes longer than running them.

#![cfg_attr(
    not(target_os = "linux"),
    allow(unused_imports, dead_code, reason = "what only the tests for Linux use")
)]
#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]
#![cfg_attr(target_os = "linux", expect(clippy::disallowed_methods, reason = "short test helpers"))]

mod accounts;
mod artifacts;
mod away;
mod branch_updates;
mod browsers;
mod budgets;
mod changes;
mod chrome;
mod code_hosts;
mod commands;
mod crashes;
mod files;
mod import;
mod import_chats;
mod install;
mod isolation;
mod limits;
mod localhost;
mod localhost_here;
mod localhost_home;
mod modal;
mod plugins;
mod plugins_add;
mod previews;
mod projects;
mod remote;
mod restarts;
mod sandboxes;
mod secrets;
mod service;
mod support;
mod tasks;
mod tools;
mod updates;
mod usage;
mod vercel;
mod workbench;

huxflux_testkit::fake_agent!();
