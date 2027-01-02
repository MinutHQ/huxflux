//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod add_plugin;
mod approve_plugin;
mod change_plugin;
mod decline_plugin;
mod hostile_plugins;
mod over_http;
mod remove_plugin;
mod report_run;
mod support;
