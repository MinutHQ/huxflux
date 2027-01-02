//! Tasks, against a real database. The test plays the machines and agents.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod accept_merged;
mod assign_task;
mod block_task;
mod change_task;
mod check_task;
mod close_task;
mod comment_task;
mod continue_task;
mod create_task;
mod evidence;
mod finish_task;
mod links;
mod order_task;
mod reopen_task;
mod return_task;
mod review_task;
mod set_project_gates;
mod settle_repository;
mod support;
mod tools;
mod undo_change;
mod upgrade;
