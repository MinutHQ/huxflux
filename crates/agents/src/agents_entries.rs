//! What a chat shows.

use huxflux_kernel::{AgentId, EntryId, Result, TurnId};
use huxflux_protocol::Failure;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    agents_emoji::Reaction, agents_entry_store, agents_model::Turn, agents_replies::entry_not_found,
    agents_turn::TurnState,
};

/// One item in the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Entry {
    /// Load older entries with this.
    pub position: u64,
    /// It is new to the user if this is larger than `read_to` of the agent.
    pub seq: u64,
    pub id: EntryId,
    pub turn: TurnId,
    /// When it began. Missing for what an earlier version of the hub saved.
    pub at_ms: Option<i64>,
    /// When the tool was done, for a `tool_call` that has finished or failed.
    pub ended_at_ms: Option<i64>,
    /// `KnownEntry` has the kinds and what each has as `content`. Ignore those that you don't know.
    pub kind: String,
    pub content: Value,
    /// Emoji on it, in the order in which they came. `entry.reactions` replaces them.
    pub reactions: Vec<Reaction>,
    /// Missing if the user hasn't pinned it. `entry.pinned` changes it.
    pub pinned_at_ms: Option<i64>,
}

/// One turn of a chat: the agent works until it is done, or needs a new message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChatTurn {
    pub id: TurnId,
    /// The message that began it.
    pub message: EntryId,
    pub state: TurnState,
    /// Why it failed.
    pub failure: Option<Failure>,
    /// The user has seen the failure, and leaves it as it is.
    pub dismissed: bool,
    /// With getting its folder ready. Missing if an earlier version saved it, or if it was copied from another chat.
    pub started_at_ms: Option<i64>,
    /// Missing while it goes on. The time in between includes waiting for the user.
    pub ended_at_ms: Option<i64>,
}

impl From<Turn> for ChatTurn {
    fn from(turn: Turn) -> Self {
        Self {
            id: turn.id,
            message: turn.message,
            state: turn.state,
            failure: turn.failure,
            dismissed: turn.dismissed,
            started_at_ms: turn.started_at_ms,
            ended_at_ms: turn.ended_at_ms,
        }
    }
}

/// The next entries after this position, the newest of them first.
pub fn transcript_after(
    connection: &Connection,
    agent: AgentId,
    after: u64,
    limit: u32,
) -> Result<Vec<Entry>> {
    agents_entry_store::entries_after(connection, agent, after, limit)
}

/// An entry with what came before and after it, the newest first.
pub fn transcript_around(
    connection: &Connection,
    agent: AgentId,
    entry: EntryId,
    limit: u32,
) -> Result<Vec<Entry>> {
    let found = agents_entry_store::visible_entry(connection, agent, entry)?.ok_or_else(entry_not_found)?;
    let after = limit / 2;
    let mut all = agents_entry_store::entries_after(connection, agent, found.position, after)?;
    all.extend(agents_entry_store::entries(connection, agent, Some(found.position + 1), limit - after)?);
    Ok(all)
}
