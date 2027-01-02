//! They run a real browser. It has to be asked for by name, because not every computer has one:
//! `cargo nextest run -p huxflux-pages --run-ignored all`. Then they fail if it doesn't work.

#![cfg(unix)]
#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]
#![cfg_attr(target_os = "linux", expect(clippy::duplicate_mod, reason = "both ways pass the same tests"))]

mod beside;
mod escapes;
mod support;
#[cfg(target_os = "linux")]
mod within;

/// `hux`, as it starts inside.
#[test]
fn inside() {
    support::hux_if_asked();
}
