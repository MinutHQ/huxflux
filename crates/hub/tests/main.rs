//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod access;
mod api;
mod artifact_keys;
mod connections;
mod events;
mod gitlab;
mod links;
mod needs_you;
mod notifications;
mod outside;
mod policy;
mod projects;
mod reading;
mod remote;
mod remote_sign_in;
mod sealed;
mod support;
mod tasks;
mod upgraded_access;
mod without_trackers;
