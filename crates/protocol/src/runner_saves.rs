//! Going back to the files of an earlier moment.

use huxflux_kernel::{TurnId, WorkspaceId};
use serde::{Deserialize, Serialize};

pub const RESTORE_FILES: &str = "restore_files";
/// The machine kept the files as they were when this turn started. Their name is the turn's ID.
pub const TURN_SAVED: &str = "turn.saved";
/// Where the harness can go on from later. Sent just before the turn ends.
pub const TURN_CURSOR: &str = "turn.cursor";
/// A turn with `fork_at` didn't start, because the harness can't go on from there.
pub const FORK_FAILED: &str = "fork_failed";
/// The harness no longer has the conversation. A turn can fail with this before or after it started.
pub const SESSION_LOST: &str = "session_lost";

/// First keeps the files as they are now. Fails and changes nothing if that would lose one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreFiles {
    pub workspace: WorkspaceId,
    pub saved: String,
    pub keep_as: String,
}

/// The files of a workspace at one moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyFiles {
    pub workspace: WorkspaceId,
    /// What they were kept as. Missing for the files as they are now.
    pub saved: Option<String>,
}

/// Content of `turn.saved`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnSaved {
    pub turn: TurnId,
}

/// Content of `turn.cursor`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCursor {
    pub turn: TurnId,
    /// Has a meaning only for the harness, together with the turn's session.
    pub cursor: String,
}
