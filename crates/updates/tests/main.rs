//! When the hub and the machines change their version, with real downloads. The test plays the machines and the
//! process around the hub.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod cancel_update;
mod change_updates;
mod events;
mod install_update;
mod machines;
mod over_http;
mod support;
