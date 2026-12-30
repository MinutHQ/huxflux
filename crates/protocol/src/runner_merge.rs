//! Putting the work of one workspace into another line of its repository.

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
