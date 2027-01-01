//! Most of them run a real Chromium with the extension in it. Those have to be asked for by name, because not every
//! computer has one: `cargo nextest run -p huxflux-chrome --run-ignored all`. Then they fail if it doesn't work.

#![cfg(target_os = "linux")]
#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod connecting;
mod hostile;
mod strangers;
mod support;
mod tabs;
mod user;

/// What Chrome starts, which is `hux` outside of tests.
#[test]
fn host() {
    support::host_if_asked();
}
