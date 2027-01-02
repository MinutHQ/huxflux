//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::indexing_slicing, clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_part;
mod download;
mod files_zip;
mod find_missing;
mod keep_picture;
mod receive_file;
mod remove_unused;
mod save_file;
mod start_upload;
mod stop_using;
mod support;
mod use_file;
