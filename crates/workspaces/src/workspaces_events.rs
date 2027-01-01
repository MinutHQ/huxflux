//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{MachineId, WorkspaceId};
use huxflux_protocol::OpenPort;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    workspaces_changes::News,
    workspaces_merges::Merge,
    workspaces_model::{Repository, SavedCopy, Work, Workspace},
    workspaces_setup::{Setup, SetupScript},
    workspaces_source_control::SourceControl,
};

/// What happened with repositories and the places where agents work.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum WorkspaceEvent {
    /// There is a new repository.
    #[serde(rename = "repository.added")]
    RepositoryAdded(Repository),
    /// It has another name or base.
    #[serde(rename = "repository.changed")]
    RepositoryChanged(Repository),
    /// The user has taken it from the list, and its chats are archived.
    #[serde(rename = "repository.removed")]
    RepositoryRemoved {},
    /// Where a machine has this repository.
    #[serde(rename = "repository.folder_set")]
    RepositoryFolderSet { machine: MachineId, folder: String },
    /// What runs in each new workspace.
    #[serde(rename = "repository.setup_script_changed")]
    SetupScriptChanged(Option<SetupScript>),
    /// What starts the program in a workspace.
    #[serde(rename = "repository.run_script_changed")]
    RunScriptChanged(Option<String>),
    /// How new work starts and how work is updated, in every repository.
    #[serde(rename = "source_control.changed")]
    SourceControlChanged(SourceControl),
    /// There is a workspace, and its files come when they are needed.
    #[serde(rename = "workspace.planned")]
    Planned(Workspace),
    /// Its files are being prepared.
    #[serde(rename = "workspace.created")]
    Preparing(Workspace),
    /// Agents can work in it.
    #[serde(rename = "workspace.ready")]
    Ready(Workspace),
    /// It could not be prepared.
    #[serde(rename = "workspace.failed")]
    Failed(Workspace),
    /// It is being deleted.
    #[serde(rename = "workspace.removing")]
    Removing(Workspace),
    /// It is gone.
    #[serde(rename = "workspace.removed")]
    Removed(Workspace),
    /// It is on another line, such as a branch.
    #[serde(rename = "workspace.line_changed")]
    LineChanged(Workspace),
    /// Its changed files. Apply this to the list you have.
    #[serde(rename = "workspace.changes")]
    Changes(News),
    /// Whether an app shows its changed files.
    #[serde(rename = "workspace.shown")]
    Shown { shown: bool },
    /// Work of it can be found elsewhere.
    #[serde(rename = "workspace.published")]
    Published(Work),
    /// How a merge into another line is going.
    #[serde(rename = "workspace.merge_changed")]
    MergeChanged(Merge),
    /// How its setup script is going.
    #[serde(rename = "workspace.setup_changed")]
    SetupChanged(Setup),
    /// Unfinished work was saved on the hub.
    #[serde(rename = "workspace.saved")]
    Saved(SavedCopy),
    /// Saved work is gone.
    #[serde(rename = "workspace.saved_removed")]
    SavedRemoved { id: i64 },
    /// Its agent uses a browser.
    #[serde(rename = "workspace.browser_opened")]
    BrowserOpened { id: WorkspaceId },
    /// The browser of its agent is closed.
    #[serde(rename = "workspace.browser_closed")]
    BrowserClosed { id: WorkspaceId },
    /// What runs in it. Load the list if you show it.
    #[serde(rename = "workspace.processes_changed")]
    ProcessesChanged { id: WorkspaceId, running: usize, ports: Vec<OpenPort>, left_running: usize },
}

impl Happened for WorkspaceEvent {}
