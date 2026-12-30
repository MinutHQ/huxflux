//! Web Push and webhooks against servers on this computer. No real service is ever contacted.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failed test should stop here")]

mod device;
mod server;
mod web_push;
mod webhook;
