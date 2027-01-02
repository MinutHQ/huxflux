#![expect(clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod create_credential;
mod create_profile;
mod give_access;
mod give_credential;
mod remove_credential;
mod remove_profile;
mod set_access;
mod support;
mod update_profile;
