//! One test program for the whole crate: linking many takes longer than running them.

#![expect(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed test should stop here"
)]

mod answer_request;
mod any_order;
mod apply_preset;
mod authorize;
mod copy_levels;
mod record_grant;
mod revoke_grant;
mod set_level;
mod support;
