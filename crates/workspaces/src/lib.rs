//! Repositories, and the folders agents work in, as the hub sees them.

mod workspaces_addresses;
mod workspaces_events;
mod commands {
    pub(crate) mod add_repository;
    pub(crate) mod adopt_workspace;
    pub(crate) mod begin_workspace;
    pub(crate) mod change_repository;
    pub(crate) mod create_workspace;
    pub(crate) mod forget_saved_work;
    pub(crate) mod hide_repository;
    pub(crate) mod keep_saved_work;
    pub(crate) mod merge_work;
    pub(crate) mod plan_again;
    pub(crate) mod plan_workspace;
    pub(crate) mod read_changes;
    pub(crate) mod remove_workspace;
    pub(crate) mod rename_line;
    pub(crate) mod run_setup;
    pub(crate) mod set_project_line;
    pub(crate) mod set_repository_folder;
    pub(crate) mod set_run_script;
    pub(crate) mod set_setup_script;
    pub(crate) mod set_source_control;
}
mod workspaces_changes;
mod workspaces_earlier_store;
mod workspaces_folder_check;
mod workspaces_http;
mod workspaces_lines_store;
mod workspaces_merges;
mod workspaces_model;
mod workspaces_queries;
mod workspaces_reactions;
mod workspaces_repositories_http;
mod workspaces_repositories_store;
mod workspaces_rescue;
mod workspaces_saved_store;
mod workspaces_setup;
mod workspaces_setup_store;
mod workspaces_source_control;
mod workspaces_source_control_http;
mod workspaces_source_control_store;
mod workspaces_store;
mod workspaces_viewers;

pub use commands::{
    add_repository::{AddedRepository, NewRepository, add_repository, add_repository_in},
    adopt_workspace::adopt_workspace,
    begin_workspace::begin_workspace,
    change_repository::change_repository,
    create_workspace::{create_workspace, source},
    forget_saved_work::{delete_saved_work, forget_old_work},
    hide_repository::hide_repository,
    merge_work::merge_work,
    plan_again::plan_again,
    plan_workspace::plan_workspace,
    read_changes::read_changes,
    remove_workspace::remove_workspace,
    rename_line::rename_line,
    run_setup::{begin_setup, run_setup},
    set_project_line::set_project_line,
    set_repository_folder::set_repository_folder,
    set_run_script::set_run_script,
    set_setup_script::set_setup_script,
    set_source_control::set_source_control,
};
pub use workspaces_changes::{ChangedFiles, Reading};
pub use workspaces_events::WorkspaceEvent;
pub use workspaces_folder_check::check_folder_there;
pub use workspaces_http::routes;
pub use workspaces_merges::{Merge, MergeState, NewMerge};
pub use workspaces_model::{
    EarlierWork, NewWorkspace, Place, ProjectLine, Publication, Repository, RepositoryFolder, RepositoryName,
    SavedCopy, Work, Workspace, WorkspaceState, unknown_source,
};
pub use workspaces_queries::{
    changed_files, folder_is_used, is_address, merges, places, project_line, project_lines, repositories,
    repository, repository_in, repository_like, run_script, run_script_in, setup, setup_script,
    shown_workspaces, source_control, waits_for_setup, work_in, workspace, workspaces, workspaces_on,
};
pub use workspaces_reactions::react;
pub use workspaces_rescue::{Rescue, UnsavedWork};
pub use workspaces_setup::{Setup, SetupScript, SetupState};
pub use workspaces_source_control::SourceControl;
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
    huxflux_store::Migration {
        feature: "workspaces",
        version: 7,
        sql: include_str!("../migrations/0007_setup.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 8,
        sql: include_str!("../migrations/0008_planned.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 9,
        sql: include_str!("../migrations/0009_saved.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 10,
        sql: include_str!("../migrations/0010_saved_files.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 11,
        sql: include_str!("../migrations/0011_moments.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 12,
        sql: include_str!("../migrations/0012_repository_settings.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 13,
        sql: include_str!("../migrations/0013_removed_repositories.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 14,
        sql: include_str!("../migrations/0014_source_control.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 15,
        sql: include_str!("../migrations/0015_no_passwords.sql"),
    },
    huxflux_store::Migration {
        feature: "workspaces",
        version: 16,
        sql: include_str!("../migrations/0016_no_hidden_passwords.sql"),
    },
];
