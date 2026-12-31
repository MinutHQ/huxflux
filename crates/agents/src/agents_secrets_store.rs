use huxflux_kernel::{AgentId, CredentialId, Error, RequestId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::Value;

use crate::agents_secrets::{SecretRequest, SecretState};

const COLUMNS: &str = "SELECT id, agent, project, state, wanted, asked_at_ms FROM agents_secrets";

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn read(row: &Row<'_>) -> rusqlite::Result<SecretRequest> {
    let text = |name: &str| row.get::<_, String>(name);
    Ok(SecretRequest {
        id: text("id")?.parse().map_err(broken)?,
        agent: text("agent")?.parse().map_err(broken)?,
        project: row.get::<_, Option<String>>("project")?.map(|id| id.parse()).transpose().map_err(broken)?,
        state: serde_json::from_value(Value::String(text("state")?)).map_err(broken)?,
        wanted: serde_json::from_str(&text("wanted")?).map_err(broken)?,
        asked_at_ms: row.get("asked_at_ms")?,
    })
}

fn name(state: SecretState) -> Result<String> {
    Ok(serde_json::to_value(state)?.as_str().unwrap_or_default().to_owned())
}

pub(crate) fn add(connection: &Connection, request: &SecretRequest) -> Result<()> {
    connection.execute(
        "INSERT INTO agents_secrets (id, agent, project, state, wanted, asked_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            request.id.to_string(),
            request.agent.to_string(),
            request.project.map(|id| id.to_string()),
            name(request.state)?,
            serde_json::to_string(&request.wanted)?,
            request.asked_at_ms,
        ],
    )?;
    Ok(())
}

pub(crate) fn find(connection: &Connection, id: RequestId) -> Result<SecretRequest> {
    let sql = format!("{COLUMNS} WHERE id = ?1");
    let found = connection.prepare_cached(&sql)?.query_row([id.to_string()], read).optional()?;
    found.ok_or_else(|| Error::not_found("secret_request_not_found", "There is no such request."))
}

pub(crate) fn of_agent(connection: &Connection, agent: AgentId) -> Result<Vec<SecretRequest>> {
    let mut statement = connection.prepare_cached(&format!("{COLUMNS} WHERE agent = ?1 ORDER BY id"))?;
    let rows = statement.query_map([agent.to_string()], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Those that the user can still answer.
pub(crate) fn open(connection: &Connection) -> Result<Vec<SecretRequest>> {
    let sql = format!("{COLUMNS} WHERE state IN ('waiting', 'later') ORDER BY id");
    let mut statement = connection.prepare_cached(&sql)?;
    let rows = statement.query_map([], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn answer(
    connection: &Connection,
    id: RequestId,
    state: SecretState,
    credential: Option<CredentialId>,
) -> Result<()> {
    connection.execute(
        "UPDATE agents_secrets SET state = ?2, credential = ?3 WHERE id = ?1",
        params![id.to_string(), name(state)?, credential.map(|id| id.to_string())],
    )?;
    Ok(())
}
