//! Which files of a workspace differ from what its work started from.

use huxflux_kernel::WorkspaceId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::Failure;

pub const FOLLOW_CHANGES: &str = "follow_changes";
pub const READ_CHANGES: &str = "read_changes";
pub const WORKSPACE_CHANGES: &str = "workspace.changes";

/// Keep reporting the changed files, or stop doing so. Following starts with the whole list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowChanges {
    pub workspace: WorkspaceId,
    pub follow: bool,
}

/// Report the whole list once. It is sent before this is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadChanges {
    pub workspace: WorkspaceId,
}

/// Content of `workspace.changes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceChanges {
    pub workspace: WorkspaceId,
    /// `files` is the whole list, and not only what is new since the last message.
    pub all: bool,
    pub files: Vec<Change>,
    /// Paths that are no longer changed.
    pub gone: Vec<String>,
    /// How many more files changed than fit in the list.
    pub left_out: u64,
    /// Why the files couldn't be read. The last known list is then still the best there is.
    pub failure: Option<Failure>,
    /// Why changes can't be noticed at once. The files are then read every few seconds.
    pub delayed: Option<Failure>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Change {
    /// From the top of the workspace, with `/` between folders.
    pub path: String,
    #[serde(flatten)]
    pub kind: ChangeKind,
    /// Missing for files that aren't text or are very large.
    pub lines: Option<Lines>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Edited,
    Deleted,
    Renamed { from: String },
    Conflicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Lines {
    pub added: u64,
    pub removed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_flat() {
        let change = Change {
            path: "b".into(),
            kind: ChangeKind::Renamed { from: "a".into() },
            lines: Some(Lines { added: 1, removed: 0 }),
        };
        let text = r#"{"path":"b","kind":"renamed","from":"a","lines":{"added":1,"removed":0}}"#;
        assert_eq!(serde_json::to_string(&change).ok().as_deref(), Some(text));
        assert_eq!(serde_json::from_str(text).ok(), Some(change));
    }
}
