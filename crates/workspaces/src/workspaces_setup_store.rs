use huxflux_kernel::{CommandId, MachineId, RepositoryId, Result, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    workspaces_setup::{Setup, SetupScript, SetupState},
    workspaces_store::{json, parsed, required},
};

pub(crate) fn script(connection: &Connection, repository: RepositoryId) -> Result<Option<SetupScript>> {
    let found = connection
        .prepare_cached("SELECT script, wait FROM workspaces_setup_scripts WHERE repository = ?1")?
        .query_row([repository.to_string()], |row| {
            Ok(SetupScript { script: row.get("script")?, wait: row.get("wait")? })
        })
        .optional()?;
    Ok(found)
}

pub(crate) fn save_script(
    connection: &Connection,
    repository: RepositoryId,
    script: Option<&SetupScript>,
) -> Result<()> {
    let repository = repository.to_string();
    connection.execute("DELETE FROM workspaces_setup_scripts WHERE repository = ?1", [&repository])?;
    if let Some(SetupScript { script, wait }) = script {
        let sql = "INSERT INTO workspaces_setup_scripts (repository, script, wait) VALUES (?1, ?2, ?3)";
        connection.execute(sql, params![repository, script, wait])?;
    }
    Ok(())
}

fn setup_row(row: &Row<'_>) -> rusqlite::Result<Setup> {
    let state: String = row.get("state")?;
    let state = SetupState::ALL.into_iter().find(|known| known.as_str() == state);
    Ok(Setup {
        state: required(state, "state")?,
        terminal: required(parsed(row, "terminal")?, "terminal")?,
        wait: row.get("wait")?,
        exit: row.get("exit")?,
        output: row.get("output")?,
        failure: row.get::<_, Option<String>>("failure")?.map(|text| json(&text)).transpose()?,
    })
}

pub(crate) fn setup(connection: &Connection, id: WorkspaceId) -> Result<Option<Setup>> {
    let found = connection
        .prepare_cached("SELECT * FROM workspaces_setups WHERE workspace = ?1")?
        .query_row([id.to_string()], setup_row)
        .optional()?;
    Ok(found)
}

/// The one that waits for this command.
pub(crate) fn setup_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<(WorkspaceId, Setup)>> {
    let sql = "SELECT setups.* FROM workspaces_setups AS setups
        JOIN workspaces ON workspaces.id = setups.workspace AND workspaces.machine = ?1
        WHERE setups.command = ?2 AND setups.state = 'running'";
    let read = |row: &Row<'_>| Ok((required(parsed(row, "workspace")?, "workspace")?, setup_row(row)?));
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_row([machine.to_string(), command.to_string()], read).optional()?)
}

pub(crate) fn forget(connection: &Connection, id: WorkspaceId) -> Result<()> {
    connection.execute("DELETE FROM workspaces_setups WHERE workspace = ?1", [id.to_string()])?;
    Ok(())
}

/// Replaces the last one.
pub(crate) fn begin(
    connection: &Connection,
    id: WorkspaceId,
    setup: &Setup,
    command: CommandId,
) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO workspaces_setups (workspace, command, terminal, state, wait, output)
         VALUES (?1, ?2, ?3, ?4, ?5, '')",
        params![
            id.to_string(),
            command.to_string(),
            setup.terminal.to_string(),
            setup.state.as_str(),
            setup.wait
        ],
    )?;
    Ok(())
}

pub(crate) fn save_end(connection: &Connection, id: WorkspaceId, setup: &Setup) -> Result<()> {
    let failure = setup.failure.as_ref().map(serde_json::to_string).transpose()?;
    connection.execute(
        "UPDATE workspaces_setups SET state = ?2, exit = ?3, output = ?4, failure = ?5 WHERE workspace = ?1",
        params![id.to_string(), setup.state.as_str(), setup.exit, setup.output, failure],
    )?;
    Ok(())
}
