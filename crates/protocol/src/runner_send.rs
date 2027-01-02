use huxflux_kernel::{FileHash, WorkspaceId};
use serde::{Deserialize, Serialize};

use crate::Limits;

pub const COMMIT_WORK: &str = "commit_work";
/// Has a `WorkspacePlace`, and is answered with a `PushedWork`.
pub const PUSH_WORK: &str = "push_work";

/// Has a `SaveWork`, and is answered with a `SavedWork`.
pub const SAVE_WORK: &str = "save_work";

/// Ends the checks of a `COMMIT_WORK`, which then fails. Has a `WorkspacePlace`, and is answered at once.
pub const STOP_CHECKS: &str = "stop_checks";

/// Answered with a `CommittedWork`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitWork {
    pub workspace: WorkspaceId,
    pub message: String,
    /// What the checks of the repository can access: the same as the agent there, because it can have written them.
    pub limits: Limits,
    /// Commits without running them.
    pub without_checks: bool,
    /// How long they may take.
    pub seconds: u32,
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

/// Bring everything that is only on this machine to the hub, because the machine is about to go away.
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
    /// Missing if nothing was brought away, or it was only a try.
    pub file: Option<SavedFile>,
    /// What could not be saved, such as very large files.
    pub left_out: Vec<String>,
    /// Where the work is now. Missing if it hasn't begun, or from an older runner.
    #[serde(default)]
    pub now: Option<Moment>,
}

/// How the work in a workspace was. Together with what the repository's origin has and the saved files, that is enough
/// to go on with it on another machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moment {
    /// The newest revision.
    pub revision: String,
    /// The revision with the files as they were. It is the same one if nothing was unfinished.
    pub files: String,
}

/// Go on with work from another machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restore {
    pub was: Moment,
    /// From the hub. If `was.files` is in one of them, that is the first.
    pub files: Vec<SavedFile>,
}

/// On the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SavedFile {
    pub hash: FileHash,
    pub name: String,
    pub size: u64,
}
