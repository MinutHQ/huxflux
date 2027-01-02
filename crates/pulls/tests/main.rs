//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_opened;
mod archiving;
mod asking;
mod check_code_host;
mod finding;
mod link_pull;
mod merge;
mod merge_effects;
mod news;
mod pass_on_news;
mod refresh_pull;
mod review;
mod service;
mod set_pull_news;
mod support;
mod unlink_pull;
