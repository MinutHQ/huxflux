//! Web Push, webhooks and email against servers on this computer. No real service is ever contacted.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failed test should stop here")]

mod email;
mod mail_server;
mod server;
mod web_push;
mod webhook;
