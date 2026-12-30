//! Repositories, and the folders agents work in, as the hub sees them.

mod commands {
    pub(crate) mod add_repository;
    pub(crate) mod create_workspace;
    pub(crate) mod merge_work;
    pub(crate) mod read_changes;
    pub(crate) mod remove_workspace;
    pub(crate) mod rename_line;
    pub(crate) mod set_project_line;
    pub(crate) mod set_repository_folder;
}
mod workspaces_changes;
mod workspaces_http;
mod workspaces_lines_store;
mod workspaces_merges;
mod workspaces_model;
mod workspaces_queries;
mod workspaces_reactions;
mod workspaces_store;
mod workspaces_viewers;

pub use commands::{
    add_repository::add_repository, create_workspace::create_workspace, merge_work::merge_work,
    read_changes::read_changes, remove_workspace::remove_workspace, rename_line::rename_line,
    set_project_line::set_project_line, set_repository_folder::set_repository_folder,
};
pub use workspaces_changes::{ChangedFiles, Reading};
pub use workspaces_http::routes;
pub use workspaces_merges::{Merge, MergeState, NewMerge};
pub use workspaces_model::{
    NewWorkspace, ProjectLine, Publication, Repository, Work, Workspace, WorkspaceState,
};
pub use workspaces_queries::{
    changed_files, merges, project_line, project_lines, repositories, shown_workspaces, work_in, workspace,
    workspaces,
};
pub use workspaces_reactions::react;
pub use workspaces_viewers::{Showing, Viewers};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "workspaces",
        version: 1,
        sql: include_str!("../migrations/0001_workspaces.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 2,
        sql: include_str!("../migrations/0002_published.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 3,
        sql: include_str!("../migrations/0003_changes.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 4,
        sql: include_str!("../migrations/0004_merges.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 5,
        sql: include_str!("../migrations/0005_names.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 6,
        sql: include_str!("../migrations/0006_project_lines.sql"),
    },
];
