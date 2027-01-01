//! These try to break out, as a real program inside. They fail if the limits don't work: a skipped test of
//! a limit looks the same as a limit that holds.

#![cfg(unix)]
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

#[cfg(target_os = "linux")]
mod browsers;
#[cfg(target_os = "macos")]
mod browsers_mac;
mod credentials;
#[cfg(target_os = "linux")]
mod exits;
mod files;
#[cfg(target_os = "macos")]
mod mac;
mod network;
mod processes;
mod support;

/// `hux`, as the runner starts it inside.
#[test]
fn inside() {
    support::hux_if_asked();
}
