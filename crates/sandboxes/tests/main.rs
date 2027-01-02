//! Sandboxes against a real database, and a kind that only notes what it is asked.
#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod cloud;
mod create_sandbox;
mod decide_unknown;
mod kept_files;
mod pause;
mod remove_sandbox;
mod run_sandbox;
mod service;
mod set_pause;
mod set_saving;
mod support;
mod wake_sandbox;
