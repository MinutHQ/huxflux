//! One test program for the whole crate, so that it links only once.
#![expect(clippy::disallowed_methods, clippy::unwrap_used, reason = "a failed test should stop here")]

mod conversations;
mod earlier_data;
mod import_chats;
mod large;
mod leave_out_chats;
mod preview;
mod sleeping_machine;
mod start_import;
mod support;
mod twice;
