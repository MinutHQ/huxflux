use huxflux_kernel::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::agents_archiving_store::saved_archiving;

/// What the hub does by itself when a chat is done. All of it is off until the user turns it on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct Archiving {
    /// Archive a chat when its pull request is merged, whoever did that, and no other one of it is open. It finishes
    /// its turn first. It stays if it is pinned, has more messages to answer, or belongs to a project or an outside
    /// agent.
    pub archive_merged: bool,
    /// When a chat is archived, stop what its agent, its scripts and its closed terminals left running. Open terminals
    /// stay.
    pub stop_programs: bool,
}

pub fn archiving(connection: &Connection) -> Result<Archiving> {
    saved_archiving(connection)
}
