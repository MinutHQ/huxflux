use huxflux_kernel::Result;
use rusqlite::{Connection, OptionalExtension};

use crate::workspaces_source_control::SourceControl;

pub(crate) fn source_control(connection: &Connection) -> Result<SourceControl> {
    let sql = "SELECT settings FROM workspaces_source_control";
    let saved: Option<String> = connection.prepare_cached(sql)?.query_row([], |row| row.get(0)).optional()?;
    Ok(saved.map(|saved| serde_json::from_str(&saved)).transpose()?.unwrap_or_default())
}

pub(crate) fn save_source_control(connection: &Connection, settings: &SourceControl) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO workspaces_source_control (id, settings) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(settings)?])?;
    Ok(())
}
