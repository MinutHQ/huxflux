use huxflux_kernel::{FileHash, WorkspaceId};
use serde::{Deserialize, Serialize};

pub const COMMIT_WORK: &str = "commit_work";
/// Has a `WorkspacePlace`, and is answered with a `PushedWork`.
pub const PUSH_WORK: &str = "push_work";

/// Has a `SaveWork`, and is answered with a `SavedWork`.
pub const SAVE_WORK: &str = "save_work";

/// Answered with a `CommittedWork`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitWork {
    pub workspace: WorkspaceId,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CommittedWork {
    pub commit: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePlace {
    pub workspace: WorkspaceId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PushedWork {
    /// Where it went, without a password.
    pub address: String,
    pub line: String,
    pub commit: String,
}

/// Bring everything that is only on this machine somewhere else, because the machine is about to go away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveWork {
    pub workspace: WorkspaceId,
    /// What is safe already, as earlier answers named it.
    pub known: Vec<String>,
    /// The hub takes no larger file.
    pub max_bytes: u64,
    pub effort: Effort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    /// Only say what there is.
    Look,
    /// Find out whether it would work.
    Try,
    Save,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWork {
    /// Names of the work that was brought away now. Empty if there was nothing new.
    pub pieces: Vec<String>,
    /// Missing if nothing was brought away, or it was only a try for the hub.
    pub place: Option<SavedPlace>,
    /// What could not be saved, such as very large files.
    pub left_out: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SavedPlace {
    /// Where the repository came from, without a password.
    Lines { address: String, lines: Vec<String> },
    /// On the hub.
    File { hash: FileHash, name: String, size: u64 },
}
