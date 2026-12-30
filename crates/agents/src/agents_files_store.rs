use huxflux_kernel::{AgentId, CommandId, MachineId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    agents_model::AgentFile,
    agents_rows::{id, parsed},
};

fn file_row(row: &Row<'_>) -> rusqlite::Result<AgentFile> {
    Ok(AgentFile {
        id: id(row, "id")?,
        agent: id(row, "agent")?,
        path: row.get("path")?,
        file: parsed(row, "file")?,
        failure: parsed(row, "failure")?,
    })
}

pub(crate) fn add(connection: &Connection, file: &AgentFile, command: CommandId) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_files (id, agent, path, command) VALUES (?1, ?2, ?3, ?4)",
        [&file.id.to_string(), &file.agent.to_string(), &file.path, &command.to_string()],
    )?;
    Ok(())
}

pub(crate) fn save(connection: &Connection, file: &AgentFile) -> Result<()> {
    let text = file.file.as_ref().map(serde_json::to_string).transpose()?;
    let failure = file.failure.as_ref().map(serde_json::to_string).transpose()?;
    connection.execute(
        "UPDATE agents_files SET file = ?2, failure = ?3 WHERE id = ?1",
        params![file.id.to_string(), text, failure],
    )?;
    Ok(())
}

pub(crate) fn waiting_for(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<AgentFile>> {
    let sql = "SELECT f.* FROM agents_files f JOIN agents a ON a.id = f.agent
               WHERE f.command = ?1 AND a.machine = ?2";
    let params = [command.to_string(), machine.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(params, file_row).optional()?)
}

/// Newest first.
pub(crate) fn files_of(connection: &Connection, agent: AgentId) -> Result<Vec<AgentFile>> {
    let mut statement =
        connection.prepare_cached("SELECT * FROM agents_files WHERE agent = ?1 ORDER BY id DESC")?;
    Ok(statement.query_map([agent.to_string()], file_row)?.collect::<rusqlite::Result<_>>()?)
}
