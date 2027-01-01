//! Questions that a connected machine answers at once. Nothing about them is saved, so there is no answer if the
//! connection breaks. What must happen in any case is a command instead.

use huxflux_kernel::{FileHash, TerminalId, WorkspaceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{Failure, Limits, RepositorySource};

pub const LIST_FOLDER: &str = "list_folder";
pub const READ_FILE: &str = "read_file";
pub const FIND_FILES: &str = "find_files";
pub const FIND_IN_REPOSITORY: &str = "find_in_repository";
pub const COLLECT_FILES: &str = "collect_files";
pub const OPEN_TERMINAL: &str = "open_terminal";
pub const LIST_TERMINALS: &str = "list_terminals";
pub const READ_TERMINAL: &str = "read_terminal";
pub const WRITE_TERMINAL: &str = "write_terminal";
pub const RESIZE_TERMINAL: &str = "resize_terminal";
pub const CLOSE_TERMINAL: &str = "close_terminal";
pub const LOOK_FOR_PROCESSES: &str = "look_for_processes";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveQuestion {
    /// Has a meaning only on this connection.
    pub id: u64,
    pub kind: String,
    #[serde(default)]
    pub data: Value,
}

/// Answer to `look_for_processes`, which has no content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StillRunning {
    /// Whether anything runs that an agent, a terminal or a setup script started. A shell that waits doesn't count.
    pub any: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveAnswer {
    pub id: u64,
    #[serde(default)]
    pub data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// A file or folder in a workspace. Content of `list_folder` and `read_file`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePath {
    pub workspace: WorkspaceId,
    /// From the top of the workspace, with `/` in between. Empty for the top itself.
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FolderList {
    /// Folders first, then by name.
    pub entries: Vec<FolderEntry>,
    /// How many more there are than fit in the list.
    pub left_out: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FolderEntry {
    pub name: String,
    /// What a link leads to, if it is one.
    pub kind: EntryKind,
    /// Whether it is a link to another place.
    pub link: bool,
    /// In bytes, for files.
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = FolderEntryKind)]
pub enum EntryKind {
    Folder,
    File,
    /// Can't be opened: a link out of the workspace or to nothing, or a device.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FileContent {
    /// Of the whole file, in bytes.
    pub size: u64,
    #[serde(flatten)]
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = ShownFile)]
pub enum Shown {
    Text {
        text: String,
        /// The file is longer than this.
        cut: bool,
    },
    Image {
        #[schema(example = "image/png")]
        media_type: String,
        base64: String,
    },
    /// Neither text nor an image that can be shown.
    Binary,
    /// An image that is too large to show here.
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindFiles {
    pub workspace: WorkspaceId,
    #[serde(flatten)]
    pub search: Search,
}

/// Find files that a new workspace would have. Content of `find_in_repository`. Fails with `no_copy_on_machine`
/// rather than downloading anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindInRepository {
    pub repository: RepositorySource,
    /// Where the workspace would start. Without it, at the main line.
    pub base: Option<String>,
    #[serde(flatten)]
    pub search: Search,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Search {
    /// Words that the path must have, in any order.
    pub text: String,
    pub limit: usize,
    /// Also folders.
    #[serde(default)]
    pub folders: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FoundFiles {
    /// The best ones first. Ignored files are left out. A folder ends with a slash.
    pub paths: Vec<String>,
    /// False if the workspace is too large to look at everything, or more fit than are listed.
    pub complete: bool,
}

/// Send copies of these to the hub, so that they stay when the workspace is gone. Content of `collect_files`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectFiles {
    pub workspace: WorkspaceId,
    /// Files and folders in the workspace. Links are never followed.
    pub paths: Vec<String>,
    pub max_files: usize,
    /// For all of them together.
    pub max_bytes: u64,
    /// Names with a dot at the start that the user allows, such as `.well-known`. All others are refused.
    #[serde(default)]
    pub hidden: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectedFiles {
    /// In the order in which they were asked for. Those of a folder are in the order of their names.
    pub files: Vec<CollectedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectedFile {
    /// From the top of the workspace, with `/` in between.
    pub path: String,
    pub hash: FileHash,
}

/// The hub chooses the ID, so that asking twice opens one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTerminal {
    pub id: TerminalId,
    pub workspace: WorkspaceId,
    /// The run script of the repository. Otherwise a shell for the user.
    #[serde(default)]
    pub script: Option<String>,
    pub limits: Limits,
    pub size: TerminalSize,
}

/// What a terminal is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TerminalRuns {
    /// The user types there.
    #[default]
    Shell,
    SetupScript,
    RunScript,
    /// The user signs in to a harness.
    SignIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TerminalSize {
    #[schema(minimum = 1, maximum = 1000)]
    pub columns: u16,
    #[schema(minimum = 1, maximum = 1000)]
    pub rows: u16,
}

/// Content of `list_terminals`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListTerminals {
    /// Without one, those where the user signs in to a harness.
    pub workspace: Option<WorkspaceId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Terminal {
    pub id: TerminalId,
    /// Such as the name of the shell.
    pub title: String,
    #[serde(default)]
    pub runs: TerminalRuns,
    pub size: TerminalSize,
    /// Whether it reaches only what the agent of this workspace reaches.
    pub limited: bool,
    pub started_at_ms: i64,
    /// Missing while it runs.
    pub ended: Option<TerminalEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TerminalEnd {
    /// Missing if it was ended from outside.
    pub exit: Option<i32>,
}

/// Content of `close_terminal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalPlace {
    /// Missing for one where the user signs in to a harness.
    pub workspace: Option<WorkspaceId>,
    pub terminal: TerminalId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadTerminal {
    #[serde(flatten)]
    pub place: TerminalPlace,
    /// How many bytes of the output are known.
    pub after: u64,
    /// How long to wait if there is nothing new.
    pub wait_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalOutput {
    /// Where this begins. If it isn't what was asked for, the output in between is no longer kept.
    pub from: u64,
    /// Any bytes, because output can be cut inside a letter.
    pub base64: String,
    /// Set once everything was read.
    pub ended: Option<TerminalEnd>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteTerminal {
    #[serde(flatten)]
    pub place: TerminalPlace,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResizeTerminal {
    #[serde(flatten)]
    pub place: TerminalPlace,
    pub size: TerminalSize,
}
