//! Projects, against a real database. The test plays the machine and agents.
#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod answer_proposal;
mod change_project;
mod choices;
mod create_project;
mod merge_into;
mod move_project;
mod news;
mod outside_agents;
mod pin_project;
mod reached;
mod set_leader;
mod start_project;
mod support;
mod tools;
