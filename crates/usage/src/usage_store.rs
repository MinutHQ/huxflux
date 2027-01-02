//! What turns used, and running sums of it.

use std::{collections::BTreeMap, str::FromStr};

use huxflux_agents::TurnPlace;
use huxflux_kernel::{Account, AgentId, MachineId, ProjectId, Result, TurnId};
use huxflux_protocol::{Cost, TokenUse};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, params, types::Type};

use crate::{
    usage_model::{AccountHour, Sum, TurnUsage},
    usage_recent::AgentPart,
};

pub(crate) fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    let broken = |error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error));
    row.get::<_, String>(column)?.parse().map_err(broken)
}

fn tokens(row: &Row<'_>) -> rusqlite::Result<Option<TokenUse>> {
    let Some(total) = row.get("total")? else { return Ok(None) };
    Ok(Some(TokenUse {
        total,
        input: row.get("input")?,
        cache_read: row.get("cache_read")?,
        cache_written: row.get("cache_written")?,
        output: row.get("output")?,
    }))
}

/// A place in the sums.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    agent: String,
    project: String,
    machine: String,
    harness: String,
    account: String,
    hour: i64,
}

impl Slot {
    pub(crate) fn new(place: &TurnPlace, machine: MachineId, hour: i64) -> Self {
        Self {
            agent: place.agent.to_string(),
            project: place.project.map(|project| project.to_string()).unwrap_or_default(),
            machine: machine.to_string(),
            harness: place.harness.clone(),
            account: place.account.to_string(),
            hour,
        }
    }

    fn open(&self, connection: &Connection) -> Result<()> {
        connection.execute(
            "INSERT INTO usage_hours (agent, project, machine, harness, hour, account)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT DO NOTHING",
            params![self.agent, self.project, self.machine, self.harness, self.hour, self.account],
        )?;
        Ok(())
    }
}

/// Counts the turn, once.
pub(crate) fn begin(connection: &Connection, turn: TurnId, slot: &Slot) -> Result<()> {
    let is_new = connection.execute(
        "INSERT INTO usage_turns (turn, agent, harness, hour, project, account) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT DO NOTHING",
        params![turn.to_string(), slot.agent, slot.harness, slot.hour, slot.project, slot.account],
    )? > 0;
    if is_new {
        slot.open(connection)?;
        connection.execute(
            "UPDATE usage_hours SET turns = turns + 1
             WHERE agent = ?1 AND project = ?2 AND machine = ?3 AND harness = ?4 AND hour = ?5
             AND account = ?6",
            params![slot.agent, slot.project, slot.machine, slot.harness, slot.hour, slot.account],
        )?;
    }
    Ok(())
}

/// Adding nothing to a part leaves it as it is, so one that nobody knows stays unknown.
const ADD: &str = "total = coalesce(total, 0) + ?1,
    input = CASE WHEN ?2 IS NULL THEN input ELSE coalesce(input, 0) + ?2 END,
    cache_read = CASE WHEN ?3 IS NULL THEN cache_read ELSE coalesce(cache_read, 0) + ?3 END,
    cache_written = CASE WHEN ?4 IS NULL THEN cache_written ELSE coalesce(cache_written, 0) + ?4 END,
    output = CASE WHEN ?5 IS NULL THEN output ELSE coalesce(output, 0) + ?5 END";

/// The turn must have begun.
pub(crate) fn add_tokens(connection: &Connection, turn: TurnId, slot: &Slot, used: &TokenUse) -> Result<()> {
    let turn = turn.to_string();
    // In the hour in which the turn was counted, or it would be missing there.
    connection.execute(
        "UPDATE usage_hours SET turns_counted = turns_counted + 1
         FROM usage_turns t WHERE t.turn = ?1 AND t.total IS NULL AND usage_hours.agent = t.agent
         AND usage_hours.project = t.project AND usage_hours.machine = ?2
         AND usage_hours.harness = t.harness AND usage_hours.account = t.account AND usage_hours.hour = t.hour",
        [&turn, &slot.machine],
    )?;
    let TokenUse { total, input, cache_read, cache_written, output } = used;
    connection.execute(
        &format!("UPDATE usage_turns SET {ADD} WHERE turn = ?6"),
        params![total, input, cache_read, cache_written, output, turn],
    )?;
    slot.open(connection)?;
    connection.execute(
        &format!(
            "UPDATE usage_hours SET {ADD}
             WHERE agent = ?6 AND project = ?7 AND machine = ?8 AND harness = ?9 AND hour = ?10
             AND account = ?11"
        ),
        params![
            total,
            input,
            cache_read,
            cache_written,
            output,
            slot.agent,
            slot.project,
            slot.machine,
            slot.harness,
            slot.hour,
            slot.account
        ],
    )?;
    Ok(())
}

pub(crate) fn add_cost(connection: &Connection, turn: TurnId, slot: &Slot, more: &Cost) -> Result<()> {
    // A turn has one currency. The sums have them all.
    connection.execute(
        "UPDATE usage_turns SET currency = ?2, micros = coalesce(micros, 0) + ?3
         WHERE turn = ?1 AND (currency IS NULL OR currency = ?2)",
        params![turn.to_string(), more.currency, more.micros],
    )?;
    connection.execute(
        "INSERT INTO usage_costs (agent, project, machine, harness, hour, currency, micros, account)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (agent, project, machine, harness, account, hour, currency)
         DO UPDATE SET micros = micros + excluded.micros",
        params![
            slot.agent,
            slot.project,
            slot.machine,
            slot.harness,
            slot.hour,
            more.currency,
            more.micros,
            slot.account
        ],
    )?;
    Ok(())
}

/// Returns the last sum of this conversation, and keeps the new one instead.
pub(crate) fn swap_session_cost(
    connection: &Connection,
    place: &TurnPlace,
    session: &str,
    now: &Cost,
) -> Result<Option<Cost>> {
    let agent = place.agent.to_string();
    let sql = "SELECT * FROM usage_sessions WHERE agent = ?1 AND harness = ?2 AND session = ?3";
    let read = |row: &Row<'_>| Ok(Cost { currency: row.get("currency")?, micros: row.get("micros")? });
    let before = connection.query_row(sql, [&agent, &place.harness, session], read).optional()?;
    connection.execute(
        "INSERT OR REPLACE INTO usage_sessions (agent, harness, session, currency, micros)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![agent, place.harness, session, now.currency, now.micros],
    )?;
    Ok(before)
}

/// The newest first.
pub(crate) fn turns(
    connection: &Connection,
    agent: AgentId,
    before: Option<TurnId>,
    most: u32,
) -> Result<Vec<TurnUsage>> {
    // IDs sort by time.
    let sql = "SELECT * FROM usage_turns WHERE agent = ?1 AND (?2 IS NULL OR turn < ?2)
               ORDER BY turn DESC LIMIT ?3";
    let read = |row: &Row<'_>| {
        let currency: Option<String> = row.get("currency")?;
        let micros = row.get::<_, Option<u64>>("micros")?.unwrap_or(0);
        Ok(TurnUsage {
            turn: id(row, "turn")?,
            harness: row.get("harness")?,
            account: id(row, "account")?,
            tokens: tokens(row)?,
            cost: currency.map(|currency| Cost { currency, micros }),
        })
    };
    let before = before.map(|turn| turn.to_string());
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map(params![agent.to_string(), before, most], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One sum for each `key`, which is made of `columns`.
fn sums<K: Ord>(
    connection: &Connection,
    columns: &str,
    filter: &str,
    param: &dyn ToSql,
    key: fn(&Row<'_>) -> rusqlite::Result<K>,
) -> Result<BTreeMap<K, Sum>> {
    let sql = format!(
        "SELECT {columns}, sum(total) AS total, sum(input) AS input, sum(cache_read) AS cache_read,
         sum(cache_written) AS cache_written, sum(output) AS output, sum(turns) AS turns,
         sum(turns - turns_counted) AS turns_unknown FROM usage_hours WHERE {filter} GROUP BY {columns}"
    );
    let read = |row: &Row<'_>| {
        let (turns, turns_unknown) = (row.get("turns")?, row.get("turns_unknown")?);
        Ok((key(row)?, Sum { tokens: tokens(row)?, costs: Vec::new(), turns, turns_unknown }))
    };
    let mut statement = connection.prepare_cached(&sql)?;
    let mut found = statement.query_map([param], read)?.collect::<rusqlite::Result<BTreeMap<K, Sum>>>()?;
    let sql = format!(
        "SELECT {columns}, currency, sum(micros) AS micros FROM usage_costs
         WHERE {filter} GROUP BY {columns}, currency"
    );
    let read =
        |row: &Row<'_>| Ok((key(row)?, Cost { currency: row.get("currency")?, micros: row.get("micros")? }));
    for row in connection.prepare_cached(&sql)?.query_map([param], read)? {
        let (key, cost) = row?;
        found.entry(key).or_default().add_cost(&cost);
    }
    Ok(found)
}

pub(crate) fn of_agent(connection: &Connection, agent: AgentId) -> Result<Sum> {
    let mut found = sums(connection, "agent", "agent = ?1", &agent.to_string(), |_| Ok(()))?;
    Ok(found.remove(&()).unwrap_or_default())
}

pub(crate) fn of_project(connection: &Connection, project: ProjectId) -> Result<BTreeMap<AgentId, Sum>> {
    sums(connection, "agent", "project = ?1", &project.to_string(), |row| id(row, "agent"))
}

pub(crate) fn since(connection: &Connection, first_hour: i64) -> Result<Vec<AccountHour>> {
    let key =
        |row: &Row<'_>| Ok((row.get("hour")?, id(row, "machine")?, row.get("harness")?, id(row, "account")?));
    let found: BTreeMap<(i64, MachineId, String, Account), _> =
        sums(connection, "hour, machine, harness, account", "hour >= ?1", &first_hour, key)?;
    let one = |((hour, machine, harness, account), sum)| AccountHour { hour, machine, harness, account, sum };
    Ok(found.into_iter().map(one).collect())
}

/// What each agent used with each account.
pub(crate) fn parts_since(connection: &Connection, first_hour: i64) -> Result<Vec<AgentPart>> {
    let key = |row: &Row<'_>| {
        Ok((id(row, "agent")?, id(row, "machine")?, row.get("harness")?, id(row, "account")?))
    };
    let found: BTreeMap<(AgentId, MachineId, String, Account), _> =
        sums(connection, "agent, machine, harness, account", "hour >= ?1", &first_hour, key)?;
    let one = |((agent, machine, harness, account), sum)| AgentPart { agent, machine, harness, account, sum };
    Ok(found.into_iter().map(one).collect())
}
