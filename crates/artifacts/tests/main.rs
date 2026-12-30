//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod app_view;
mod comment_artifact;
mod over_http;
mod publish_artifact;
mod remove_artifact;
mod remove_comment;
mod send_comments;
mod set_artifact_settings;
mod support;
mod tools;
mod views;
