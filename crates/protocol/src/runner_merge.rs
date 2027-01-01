//! Putting the work of one workspace into another line of its repository, and the other way around.

use huxflux_kernel::WorkspaceId;
use serde::{Deserialize, Serialize};

pub const MERGE: &str = "merge";

/// Doing it twice has the same result as once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub workspace: WorkspaceId,
    /// Exactly this work. Without it, everything that is there now, and then all of it must be saved.
    pub revision: Option<String>,
    pub into: String,
    /// Where `into` starts if there is no such line yet.
    pub start: Option<String>,
    pub message: String,
}

/// The result of `merge`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum MergeDone {
    Merged {
        /// What was merged.
        work: String,
        /// What the line points to now.
        revision: String,
    },
    /// Nothing changed. These files were changed on both sides.
    Conflicts { paths: Vec<String> },
}

/// Brings the newest work of the line where the workspace began into it. Answered with an `UpdatedWork`.
pub const UPDATE_WORK: &str = "update_work";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateWork {
    pub workspace: WorkspaceId,
    pub with: UpdateWith,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateWith {
    /// Adds one commit that joins both sides. Commits that others have already stay as they are.
    #[default]
    Merge,
    /// Makes the commits of the workspace again on top of the newest work, for a history in one line.
    Rebase,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum UpdatedWork {
    /// It has everything now.
    Updated { commit: String },
    /// There was nothing new.
    UpToDate { commit: String },
    /// Nothing changed. These files were changed on both sides.
    Conflicts { paths: Vec<String> },
}
