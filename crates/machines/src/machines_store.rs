use huxflux_kernel::{CommandId, MachineId, Result, SpoolId};
use huxflux_protocol::{AccessWay, Hello, KnownHarness, RunnerCommand};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::machines_model::Machine;

pub(crate) struct Link {
    pub(crate) connected: bool,
    pub(crate) connection: u64,
    pub(crate) spool: Option<SpoolId>,
    pub(crate) last_event: u64,
}

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn machine(row: &Row<'_>) -> rusqlite::Result<Machine> {
    Ok(Machine {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        name: row.get("name")?,
        connected: row.get("connected")?,
        asleep: row.get("asleep")?,
        last_seen_at_ms: row.get("last_seen_at_ms")?,
        version: row.get("version")?,
        computer: row.get("computer")?,
        harnesses: serde_json::from_str(&row.get::<_, String>("harnesses")?).map_err(broken)?,
        access: serde_json::from_str(&row.get::<_, String>("access")?).map_err(broken)?,
    })
}

pub(crate) fn machines(connection: &Connection) -> Result<Vec<Machine>> {
    let mut statement = connection.prepare_cached("SELECT * FROM machines ORDER BY id")?;
    let machines = statement.query_map([], machine)?.collect::<rusqlite::Result<_>>()?;
    Ok(machines)
}

pub(crate) fn machine_with_token(connection: &Connection, token_hash: &str) -> Result<Option<Machine>> {
    let found = connection
        .prepare_cached("SELECT * FROM machines WHERE token_hash = ?1")?
        .query_row([token_hash], machine)
        .optional()?;
    Ok(found)
}

pub(crate) fn add_machine(
    connection: &Connection,
    id: MachineId,
    name: &str,
    token_hash: &str,
    now: Timestamp,
) -> Result<()> {
    connection.execute(
        "INSERT INTO machines (id, name, token_hash, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
        params![id.to_string(), name, token_hash, now.as_millisecond()],
    )?;
    Ok(())
}

pub(crate) fn save_token(connection: &Connection, id: MachineId, token_hash: &str) -> Result<bool> {
    let sql = "UPDATE machines SET token_hash = ?2 WHERE id = ?1";
    Ok(connection.execute(sql, params![id.to_string(), token_hash])? > 0)
}

pub(crate) fn save_own_code(
    connection: &Connection,
    id: MachineId,
    code_hash: &str,
    until_ms: i64,
) -> Result<bool> {
    let sql = "UPDATE machines SET own_code = ?2, own_code_until_ms = ?3 WHERE id = ?1";
    Ok(connection.execute(sql, params![id.to_string(), code_hash, until_ms])? > 0)
}

pub(crate) fn has_own_code(connection: &Connection, id: MachineId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM machines WHERE id = ?1 AND own_code IS NOT NULL)";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

/// The machine that the code is for. It works only once.
pub(crate) fn use_own_code(
    connection: &Connection,
    code_hash: &str,
    now_ms: i64,
) -> Result<Option<MachineId>> {
    let sql = "UPDATE machines SET own_code = NULL, own_code_until_ms = NULL, asleep = 0
               WHERE own_code = ?1 AND own_code_until_ms > ?2 RETURNING id";
    let id: Option<String> =
        connection.prepare_cached(sql)?.query_row(params![code_hash, now_ms], |row| row.get(0)).optional()?;
    Ok(id.map(|id| id.parse().map_err(broken)).transpose()?)
}

/// Whether it was awake before.
pub(crate) fn save_asleep(connection: &Connection, id: MachineId) -> Result<bool> {
    let sql = "UPDATE machines SET asleep = 1 WHERE id = ?1 AND asleep = 0";
    Ok(connection.execute(sql, [id.to_string()])? > 0)
}

pub(crate) fn name(connection: &Connection, id: MachineId) -> Result<Option<String>> {
    let mut statement = connection.prepare_cached("SELECT name FROM machines WHERE id = ?1")?;
    Ok(statement.query_row([id.to_string()], |row| row.get(0)).optional()?)
}

/// Whether it had another one before.
pub(crate) fn save_name(connection: &Connection, id: MachineId, name: &str) -> Result<bool> {
    let sql = "UPDATE machines SET name = ?2 WHERE id = ?1 AND name <> ?2";
    Ok(connection.execute(sql, [&id.to_string(), name])? > 0)
}

pub(crate) fn remove_machine(connection: &Connection, id: MachineId) -> Result<bool> {
    Ok(connection.execute("DELETE FROM machines WHERE id = ?1", [id.to_string()])? > 0)
}

/// Whether they are different from the last ones.
pub(crate) fn save_harnesses(
    connection: &Connection,
    id: MachineId,
    harnesses: &[KnownHarness],
) -> Result<bool> {
    let sql = "UPDATE machines SET harnesses = ?2 WHERE id = ?1 AND harnesses <> ?2";
    Ok(connection.execute(sql, params![id.to_string(), serde_json::to_string(harnesses)?])? > 0)
}

/// Whether it was sent others before.
pub(crate) fn save_offered(connection: &Connection, id: MachineId, harnesses: &str) -> Result<bool> {
    let sql = "UPDATE machines SET offered = ?2 WHERE id = ?1 AND offered <> ?2";
    Ok(connection.execute(sql, params![id.to_string(), harnesses])? > 0)
}

pub(crate) fn save_access(connection: &Connection, id: MachineId, ways: &[AccessWay]) -> Result<bool> {
    let sql = "UPDATE machines SET access = ?2 WHERE id = ?1 AND access <> ?2";
    Ok(connection.execute(sql, params![id.to_string(), serde_json::to_string(ways)?])? > 0)
}

pub(crate) fn is_browser_warning_seen(connection: &Connection) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM machines_browser_warning)";
    Ok(connection.prepare_cached(sql)?.query_row([], |row| row.get(0))?)
}

/// Whether this is the first time.
pub(crate) fn save_browser_warning_seen(connection: &Connection, now: Timestamp) -> Result<bool> {
    let sql = "INSERT OR IGNORE INTO machines_browser_warning (id, seen_at_ms) VALUES (1, ?1)";
    Ok(connection.execute(sql, [now.as_millisecond()])? > 0)
}

pub(crate) fn machine_with_id(connection: &Connection, id: MachineId) -> Result<Option<Machine>> {
    let found = connection
        .prepare_cached("SELECT * FROM machines WHERE id = ?1")?
        .query_row([id.to_string()], machine)
        .optional()?;
    Ok(found)
}

pub(crate) fn link(connection: &Connection, id: MachineId) -> Result<Option<Link>> {
    let link = connection
        .prepare_cached("SELECT connected, connection, spool, last_event FROM machines WHERE id = ?1")?
        .query_row([id.to_string()], |row| {
            let spool: Option<String> = row.get("spool")?;
            Ok(Link {
                connected: row.get("connected")?,
                connection: row.get("connection")?,
                spool: spool.map(|spool| spool.parse()).transpose().map_err(broken)?,
                last_event: row.get("last_event")?,
            })
        })
        .optional()?;
    Ok(link)
}

pub(crate) fn save_connected(
    connection: &Connection,
    id: MachineId,
    link: &Link,
    hello: &Hello,
    now: Timestamp,
) -> Result<()> {
    // A runner with new storage has forgotten what it was offered, and an older version couldn't use it.
    connection.execute(
        "UPDATE machines SET connected = ?2, connection = ?3, spool = ?4, last_event = ?5, version = ?6,
         last_seen_at_ms = ?7, computer = ?8,
         offered = CASE WHEN offered = '[]' OR (spool IS ?4 AND version IS ?6) THEN offered ELSE '' END
         WHERE id = ?1",
        params![
            id.to_string(),
            link.connected,
            link.connection,
            link.spool.map(|spool| spool.to_string()),
            link.last_event,
            hello.version,
            now.as_millisecond(),
            hello.computer
        ],
    )?;
    Ok(())
}

pub(crate) fn save_disconnected(connection: &Connection, id: MachineId, now: Timestamp) -> Result<()> {
    connection.execute(
        "UPDATE machines SET connected = 0, last_seen_at_ms = ?2 WHERE id = ?1",
        params![id.to_string(), now.as_millisecond()],
    )?;
    Ok(())
}

pub(crate) fn save_last_event(connection: &Connection, id: MachineId, seq: u64) -> Result<()> {
    connection
        .prepare_cached("UPDATE machines SET last_event = ?2 WHERE id = ?1")?
        .execute(params![id.to_string(), seq])?;
    Ok(())
}

pub(crate) fn add_command(
    connection: &Connection,
    machine: MachineId,
    command: &RunnerCommand,
) -> Result<()> {
    connection.execute(
        "INSERT INTO machines_commands (id, machine, kind, data) VALUES (?1, ?2, ?3, ?4)",
        params![command.id.to_string(), machine.to_string(), command.kind, command.data.to_string()],
    )?;
    Ok(())
}

pub(crate) fn finish_command(connection: &Connection, machine: MachineId, id: CommandId) -> Result<()> {
    connection.execute(
        "DELETE FROM machines_commands WHERE id = ?1 AND machine = ?2",
        params![id.to_string(), machine.to_string()],
    )?;
    Ok(())
}

pub(crate) fn waiting_kinds(connection: &Connection, machine: MachineId) -> Result<Vec<String>> {
    let sql = "SELECT kind FROM machines_commands WHERE machine = ?1 ORDER BY position";
    let mut statement = connection.prepare_cached(sql)?;
    let kinds = statement.query_map([machine.to_string()], |row| row.get(0))?;
    Ok(kinds.collect::<rusqlite::Result<_>>()?)
}

/// Each with its position. None while it is asleep.
pub(crate) fn waiting_commands(
    connection: &Connection,
    machine: MachineId,
    after: u64,
    limit: u32,
) -> Result<Vec<(u64, RunnerCommand)>> {
    let commands = connection
        .prepare_cached(
            "SELECT position, id, kind, data FROM machines_commands
             WHERE machine = ?1 AND position > ?2
                 AND NOT EXISTS (SELECT 1 FROM machines WHERE id = ?1 AND asleep = 1) ORDER BY position LIMIT ?3",
        )?
        .query_map(params![machine.to_string(), after, limit], |row| {
            let data: String = row.get("data")?;
            let command = RunnerCommand {
                id: row.get::<_, String>("id")?.parse().map_err(broken)?,
                kind: row.get("kind")?,
                data: serde_json::from_str(&data).map_err(broken)?,
            };
            Ok((row.get("position")?, command))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(commands)
}
