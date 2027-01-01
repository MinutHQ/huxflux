//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod add_repository;
mod adopt_workspace;
mod begin_workspace;
mod change_repository;
mod create_workspace;
mod forget_saved_work;
mod hide_repository;
mod keep_saved_work;
mod merge_work;
mod plan_again;
mod plan_workspace;
mod published;
mod read_changes;
mod remove_workspace;
mod rename_line;
mod run_setup;
mod set_project_line;
mod set_repository_folder;
mod set_run_script;
mod set_setup_script;
mod set_source_control;
mod support;
