//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod artifacts;
mod away;
mod browsers;
mod budgets;
mod changes;
mod code_hosts;
mod commands;
mod files;
mod import;
mod isolation;
mod limits;
mod modal;
mod plugins;
mod plugins_add;
mod previews;
mod projects;
mod remote;
mod restarts;
mod sandboxes;
mod secrets;
mod support;
mod tasks;
mod tools;
mod usage;
mod vercel;
mod workbench;

huxflux_testkit::fake_agent!();
