//! They run a real browser. It has to be asked for by name, because not every computer has one:
//! `cargo nextest run -p huxflux-pages --run-ignored all`. Then they fail if it doesn't work.

#![cfg(target_os = "linux")]
#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod commands;
mod limits;
mod live;
mod support;

/// `hux`, as it starts inside.
#[test]
fn inside() {
    support::hux_if_asked();
}
