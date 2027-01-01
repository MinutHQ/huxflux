use std::str::FromStr;

use huxflux_kernel::{MachineId, Result, SandboxId};
use huxflux_machines::machine_name;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::de::DeserializeOwned;

use crate::{
    sandboxes_model::Sandbox,
    sandboxes_saving::{Saving, SavingChoice},
};

fn parsed<T: FromStr>(text: &str) -> rusqlite::Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    text.parse().map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

fn word<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    serde_json::from_value(row.get::<_, String>(column)?.into())
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

fn sandbox(row: &Row<'_>) -> rusqlite::Result<Sandbox> {
    let profile: Option<String> = row.get("profile")?;
    Ok(Sandbox {
        id: parsed(&row.get::<_, String>("id")?)?,
        machine: parsed(&row.get::<_, String>("machine")?)?,
        name: row.get("name")?,
        kind: row.get("kind")?,
        image: row.get("image")?,
        runs_in: word(row, "runs_in")?,
        level: word(row, "level")?,
        profile: profile.map(|id| parsed(&id)).transpose()?,
        is_wanted: row.get("is_wanted")?,
        is_running: row.get("is_running")?,
        problem: row.get("problem")?,
        minutes: row.get("minutes")?,
        pause_minutes: row.get("pause_minutes")?,
        left_ms: row.get("left_ms")?,
        since_ms: row.get("since_ms")?,
        ends_at_ms: row.get("ends_at_ms")?,
        is_saved: row.get("is_saved")?,
        at_risk: row.get("at_risk")?,
        saving: SavingChoice { on_delete: row.get("saves_on_delete")?, on_loss: row.get("saves_on_loss")? },
        stage: word(row, "stage")?,
    })
}

/// The user can rename the machine. Its first name stays for one whose machine is gone.
fn with_name(connection: &Connection, one: Sandbox) -> Result<Sandbox> {
    Ok(match machine_name(connection, one.machine)? {
        Some(name) => Sandbox { name, ..one },
        None => one,
    })
}

pub(crate) fn sandboxes(connection: &Connection) -> Result<Vec<Sandbox>> {
    let mut statement = connection.prepare_cached("SELECT * FROM sandboxes ORDER BY id")?;
    let all: Vec<_> = statement.query_map([], sandbox)?.collect::<rusqlite::Result<_>>()?;
    all.into_iter().map(|one| with_name(connection, one)).collect()
}

pub(crate) fn find(connection: &Connection, id: SandboxId) -> Result<Option<Sandbox>> {
    let mut statement = connection.prepare_cached("SELECT * FROM sandboxes WHERE id = ?1")?;
    statement
        .query_row([id.to_string()], sandbox)
        .optional()?
        .map(|one| with_name(connection, one))
        .transpose()
}

pub(crate) fn on_machine(connection: &Connection, machine: MachineId) -> Result<Option<Sandbox>> {
    let mut statement = connection.prepare_cached("SELECT * FROM sandboxes WHERE machine = ?1")?;
    let one = statement.query_row([machine.to_string()], sandbox).optional()?;
    one.map(|one| with_name(connection, one)).transpose()
}

pub(crate) fn save(connection: &Connection, one: &Sandbox) -> Result<()> {
    connection.execute(
        "INSERT INTO sandboxes (id, machine, name, kind, image, profile, is_wanted, is_running, problem, minutes,
             since_ms, ends_at_ms, stage, is_saved, at_risk, pause_minutes, left_ms,
             saves_on_delete, saves_on_loss, runs_in, level)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
             ?21)
         ON CONFLICT (id) DO UPDATE SET is_wanted = excluded.is_wanted, is_running = excluded.is_running,
             problem = excluded.problem, since_ms = excluded.since_ms, ends_at_ms = excluded.ends_at_ms,
             stage = excluded.stage, is_saved = excluded.is_saved, at_risk = excluded.at_risk,
             pause_minutes = excluded.pause_minutes, left_ms = excluded.left_ms,
             saves_on_delete = excluded.saves_on_delete, saves_on_loss = excluded.saves_on_loss",
        params![
            one.id.to_string(),
            one.machine.to_string(),
            one.name,
            one.kind,
            one.image,
            one.profile.map(|id| id.to_string()),
            one.is_wanted,
            one.is_running,
            one.problem,
            one.minutes,
            one.since_ms,
            one.ends_at_ms,
            serde_json::to_value(one.stage)?.as_str(),
            one.is_saved,
            one.at_risk,
            one.pause_minutes,
            one.left_ms,
            one.saving.on_delete,
            one.saving.on_loss,
            serde_json::to_value(one.runs_in)?.as_str(),
            serde_json::to_value(one.level)?.as_str(),
        ],
    )?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, id: SandboxId) -> Result<()> {
    connection.execute("DELETE FROM sandboxes WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn saving(connection: &Connection) -> Result<Option<Saving>> {
    let mut statement = connection.prepare_cached("SELECT on_delete, on_loss FROM sandboxes_saving")?;
    let row = statement
        .query_row([], |row| Ok(Saving { on_delete: row.get("on_delete")?, on_loss: row.get("on_loss")? }));
    Ok(row.optional()?)
}

pub(crate) fn set_saving(connection: &Connection, saving: Saving) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO sandboxes_saving (id, on_delete, on_loss) VALUES (1, ?1, ?2)";
    connection.execute(sql, params![saving.on_delete, saving.on_loss])?;
    Ok(())
}
