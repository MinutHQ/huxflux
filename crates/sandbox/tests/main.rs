//! These try to break out, as a real program inside. On Linux they fail if bubblewrap doesn't work: a skipped test of
//! a limit looks the same as a limit that holds.

#![cfg(target_os = "linux")]
#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod browsers;
mod credentials;
mod exits;
mod files;
mod network;
mod processes;
mod support;

/// `hux`, as the runner starts it inside.
#[test]
fn inside() {
    support::hux_if_asked();
}
