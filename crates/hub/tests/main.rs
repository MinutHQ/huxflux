//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::expect_used, clippy::unwrap_used, reason = "a failed test should stop here")]

mod access;
mod api;
mod events;
mod needs_you;
mod notifications;
mod policy;
mod projects;
mod remote;
mod remote_sign_in;
mod support;
mod tasks;
mod trackers;
