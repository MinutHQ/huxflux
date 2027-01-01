//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_tools;
mod call_added_tool;
mod call_tool;
mod forget_token;
mod offer_tools;
mod over_http;
mod prepare_call;
mod save_token;
mod set_role;
mod support;
mod turn_tools;
