//! Git, following the version control standard in `vcs`.

mod git_access;
mod git_branches;
mod git_changes;
mod git_checks;
mod git_command;
mod git_home;
mod git_ignored;
mod git_line;
mod git_merge;
mod git_names;
mod git_published;
mod git_rescue;
mod git_saves;
mod git_send;
mod git_stage;
mod git_starts;
mod git_system;
mod git_update;
mod git_workspace;

pub use git_system::Git;
