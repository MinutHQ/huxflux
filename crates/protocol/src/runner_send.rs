use huxflux_kernel::WorkspaceId;
use serde::{Deserialize, Serialize};

pub const COMMIT_WORK: &str = "commit_work";
/// Has a `WorkspacePlace`, and is answered with a `PushedWork`.
pub const PUSH_WORK: &str = "push_work";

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
