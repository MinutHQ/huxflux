//! One test program for the whole crate: linking many takes longer than running them.

#![cfg_attr(
    not(target_os = "linux"),
    allow(unused_imports, dead_code, reason = "what only the tests for Linux use")
)]
#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod accounts;
mod browse;
mod browser;
mod browsers_mac;
mod changes;
mod chats;
mod chrome;
mod collect;
mod commands;
mod commits;
mod connection;
mod copies;
mod fetching;
mod files;
mod gates;
mod go_back;
mod handover;
mod harnesses;
mod hux;
mod keychain;
mod left_running;
mod leftovers;
mod limits;
mod lines;
mod mentions;
mod merge;
mod names;
mod own_folders;
mod processes;
mod published;
mod remains;
mod repositories;
mod rescue;
mod servers;
mod setup;
mod support;
mod terminals;
mod tokens;
mod tools;
mod turns;
mod updates;
mod workspaces;

huxflux_testkit::fake_agent!();

/// What runs inside of limits first. Here it is this program, and otherwise `hux`.
#[test]
fn inside() {
    limits::hux_if_asked();
}

/// What an agent starts as `security`.
#[test]
fn stand_in() {
    keychain::stand_in_if_asked();
}
