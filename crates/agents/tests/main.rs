//! One test program for the whole crate: linking many takes longer than running them.

#![expect(clippy::panic, clippy::unwrap_used, reason = "a failed test should stop here")]

mod access;
mod access_of_workers;
mod answer_approval;
mod answer_limit;
mod answer_question;
mod answer_secret;
mod any_order;
mod ask_for_secret;
mod authors;
mod cancel_message;
mod change_harness;
mod change_repository;
mod choose_for_worker;
mod commands;
mod continue_elsewhere;
mod copy_agent;
mod create_agent;
mod delete_credential;
mod dismiss_failure;
mod fetch_file;
mod follow_work;
mod go_back;
mod import_agent;
mod lost_session;
mod many_agents;
mod mark_read;
mod mark_unread;
mod open_version;
mod outside_agents;
mod quiet;
mod reactions;
mod rename_agent;
mod send_message;
mod set_choices;
mod set_limits;
mod set_naming;
mod set_settings;
mod setup;
mod stop_agent;
mod support;
mod tell_agent;
mod times;
mod upgrade;
