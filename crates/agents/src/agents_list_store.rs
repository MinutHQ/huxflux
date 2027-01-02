//! Everything that a list of agents shows, in one query for all of them.

use huxflux_kernel::{AgentId, Result};
use rusqlite::{Connection, Row};
use serde_json::Value;

use crate::{
    agents_doing::Doing,
    agents_limits::Tokens,
    agents_model::AgentRecord,
    agents_naming::NamingUse,
    agents_offered::with_changes,
    agents_reading::Marks,
    agents_reading_store::{MARKS, marks_row},
    agents_rows::{agent_row, id, json, parsed, state_of},
    agents_store::{many, one},
    agents_turn::TurnState,
    agents_usage::UsageLimit,
};

pub(crate) struct Listed {
    pub(crate) record: AgentRecord,
    pub(crate) offered: Option<Value>,
    pub(crate) turn: Option<TurnState>,
    pub(crate) doing: Option<Doing>,
    pub(crate) usage_limit: Option<UsageLimit>,
    pub(crate) is_moving: bool,
    pub(crate) waiting_messages: u32,
    pub(crate) tokens: Tokens,
    pub(crate) naming: NamingUse,
    /// Without requests for permission, which the policy has.
    pub(crate) marks: Marks,
    pub(crate) active_at_ms: Option<i64>,
    pub(crate) archived_at_ms: Option<i64>,
    pub(crate) pinned_at_ms: Option<i64>,
    pub(crate) is_deleting: bool,
}

fn select() -> String {
    format!(
        "SELECT a.*, h.settings, h.offered_settings, h.unreported, {MARKS},
         (SELECT state FROM agents_turns WHERE agent = a.id AND ended = 0) AS state,
         (SELECT doing FROM agents_turns WHERE agent = a.id AND ended = 0) AS doing,
         EXISTS (SELECT 1 FROM agents_moves WHERE agent = a.id) AS is_moving,
         (SELECT count(*) FROM agents_messages WHERE agent = a.id AND state = 'waiting') AS waiting_messages,
         (SELECT coalesce(sum(new), 0) FROM agents_tokens WHERE agent = a.id) AS new,
         (SELECT coalesce(sum(cached), 0) FROM agents_tokens WHERE agent = a.id) AS cached,
         (SELECT count(*) FROM agents_name_requests WHERE agent = a.id) AS requests,
         (SELECT coalesce(sum(tokens), 0) FROM agents_name_requests WHERE agent = a.id) AS naming_tokens,
         (SELECT failure FROM agents_name_requests WHERE agent = a.id ORDER BY position DESC LIMIT 1) AS failure,
         max(coalesce(a.created_at_ms, 0),
             coalesce((SELECT at_ms FROM agents_entries WHERE agent = a.id ORDER BY position DESC LIMIT 1), 0),
             coalesce((SELECT ended_at_ms FROM agents_turns WHERE agent = a.id ORDER BY id DESC LIMIT 1), 0))
             AS active_at_ms,
         l.turn, l.resets_at_ms, l.waiting, (SELECT harness FROM agents_turns WHERE id = l.turn) AS limited,
         (SELECT account FROM agents_turns WHERE id = l.turn) AS limited_account
         FROM agents a JOIN agents_harnesses h ON h.agent = a.id AND h.harness = a.harness
         LEFT JOIN agents_usage_limits l ON l.agent = a.id"
    )
}

fn row(row: &Row<'_>) -> rusqlite::Result<Listed> {
    let has = |column: &str| Ok::<_, rusqlite::Error>(row.get::<_, Option<String>>(column)?.is_some());
    let usage_limit = if has("turn")? {
        Some(UsageLimit {
            turn: id(row, "turn")?,
            harness: row.get("limited")?,
            account: id(row, "limited_account")?,
            resets_at_ms: row.get("resets_at_ms")?,
            waiting: row.get("waiting")?,
        })
    } else {
        None
    };
    Ok(Listed {
        record: agent_row(row)?,
        offered: with_changes(
            json(row, "offered_settings")?,
            &parsed(row, "unreported")?.unwrap_or_default(),
        ),
        turn: if has("state")? {
            Some(state_of(row, "state", &TurnState::ALL, TurnState::as_str)?)
        } else {
            None
        },
        doing: parsed(row, "doing")?,
        usage_limit,
        is_moving: row.get("is_moving")?,
        waiting_messages: row.get("waiting_messages")?,
        tokens: Tokens { new: row.get("new")?, cached: row.get("cached")? },
        naming: NamingUse {
            requests: row.get("requests")?,
            tokens: row.get("naming_tokens")?,
            failure: parsed(row, "failure")?,
        },
        marks: marks_row(row)?,
        active_at_ms: row.get::<_, Option<i64>>("active_at_ms")?.filter(|at| *at > 0),
        archived_at_ms: row.get("archived_at_ms")?,
        pinned_at_ms: row.get("pinned_at_ms")?,
        is_deleting: has("deletion")?,
    })
}

/// Without those that were deleted.
pub(crate) fn listed(connection: &Connection, archived: Option<bool>) -> Result<Vec<Listed>> {
    let sql = format!(
        "{} WHERE a.deleted_at_ms IS NULL AND (?1 IS NULL OR (a.archived_at_ms IS NOT NULL) = ?1) ORDER BY a.id",
        select()
    );
    many(connection, &sql, [archived], row)
}

pub(crate) fn listed_one(connection: &Connection, agent: AgentId) -> Result<Option<Listed>> {
    one(connection, &format!("{} WHERE a.id = ?1", select()), [agent.to_string()], row)
}
