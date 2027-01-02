//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod add_record;
mod allow_agents;
mod app_view;
mod change_comment;
mod change_record;
mod comment_artifact;
mod copy_artifact;
mod delete_version;
mod export;
mod give_artifact;
mod keep_copy;
mod merge_edits;
mod over_http;
mod publish_artifact;
mod receive_version;
mod remove_artifact;
mod remove_comment;
mod remove_record;
mod save_edited;
mod send_comments;
mod set_artifact_settings;
mod support;
mod tools;
mod views;
mod worker;
