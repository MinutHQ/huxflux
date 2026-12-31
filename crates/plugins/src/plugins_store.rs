use std::collections::BTreeMap;

use huxflux_kernel::Result;
use huxflux_tools::Audience;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::{
    plugins_id::PluginId,
    plugins_model::{PluginCopy, Record},
};

const COLUMNS: &str = "SELECT id, origin, copy, manifest, waiting_origin, waiting_copy, waiting_manifest, is_on, \
                       revision, is_running, leaders_only, project, problem, address FROM plugins";

fn broken(error: impl std::fmt::Display) -> rusqlite::Error {
    let error = std::io::Error::other(error.to_string());
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn copy(row: &Row<'_>, columns: [&str; 3]) -> rusqlite::Result<Option<PluginCopy>> {
    let [origin, copy, manifest] = columns.map(|column| row.get::<_, Option<String>>(column));
    let (Some(origin), Some(copy), Some(manifest)) = (origin?, copy?, manifest?) else { return Ok(None) };
    Ok(Some(PluginCopy { origin, copy, manifest: serde_json::from_str(&manifest).map_err(broken)? }))
}

fn record(row: &Row<'_>) -> rusqlite::Result<Record> {
    let (project, address): (Option<String>, Option<String>) = (row.get("project")?, row.get("address")?);
    Ok(Record {
        id: row.get::<_, String>("id")?.parse().map_err(broken)?,
        current: copy(row, ["origin", "copy", "manifest"])?,
        waiting: copy(row, ["waiting_origin", "waiting_copy", "waiting_manifest"])?,
        is_on: row.get("is_on")?,
        revision: row.get("revision")?,
        is_running: row.get("is_running")?,
        audience: Audience {
            leaders_only: row.get("leaders_only")?,
            project: project.map(|project| project.parse()).transpose().map_err(broken)?,
        },
        problem: row.get("problem")?,
        address: address.map(|address| address.parse()).transpose().map_err(broken)?,
    })
}

pub(crate) fn plugins(connection: &Connection) -> Result<Vec<Record>> {
    let mut query = connection.prepare_cached(&format!("{COLUMNS} ORDER BY id"))?;
    Ok(query.query_map([], record)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn plugin(connection: &Connection, id: &PluginId) -> Result<Option<Record>> {
    let sql = format!("{COLUMNS} WHERE id = ?1");
    Ok(connection.query_row(&sql, [id.as_str()], record).optional()?)
}

pub(crate) fn save(connection: &Connection, plugin: &Record) -> Result<()> {
    let parts = |copy: &Option<PluginCopy>| -> Result<[Option<String>; 3]> {
        let Some(PluginCopy { origin, copy, manifest }) = copy else { return Ok([None, None, None]) };
        Ok([Some(origin.clone()), Some(copy.clone()), Some(serde_json::to_string(manifest)?)])
    };
    let [origin, copy, manifest] = parts(&plugin.current)?;
    let [waiting_origin, waiting_copy, waiting_manifest] = parts(&plugin.waiting)?;
    connection.execute(
        "INSERT INTO plugins (id, origin, copy, manifest, waiting_origin, waiting_copy, waiting_manifest, is_on,
             revision, is_running, leaders_only, project, problem, address)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (id) DO UPDATE SET origin = excluded.origin, copy = excluded.copy,
             manifest = excluded.manifest, waiting_origin = excluded.waiting_origin, waiting_copy = excluded.waiting_copy,
             waiting_manifest = excluded.waiting_manifest, is_on = excluded.is_on, revision = excluded.revision,
             is_running = excluded.is_running, leaders_only = excluded.leaders_only,
             project = excluded.project, problem = excluded.problem,
             address = excluded.address",
        params![
            plugin.id.as_str(),
            origin,
            copy,
            manifest,
            waiting_origin,
            waiting_copy,
            waiting_manifest,
            plugin.is_on,
            plugin.revision,
            plugin.is_running,
            plugin.audience.leaders_only,
            plugin.audience.project.map(|project| project.to_string()),
            plugin.problem,
            plugin.address.as_ref().map(ToString::to_string),
        ],
    )?;
    Ok(())
}

pub(crate) fn remove(connection: &Connection, id: &PluginId) -> Result<()> {
    connection.execute("DELETE FROM plugins WHERE id = ?1", [id.as_str()])?;
    Ok(())
}

pub(crate) fn none_runs(connection: &Connection) -> Result<()> {
    connection.execute("UPDATE plugins SET is_running = 0", [])?;
    Ok(())
}

pub(crate) fn secrets(connection: &Connection, id: &PluginId) -> Result<BTreeMap<String, String>> {
    let mut query = connection.prepare_cached(
        "SELECT name, unseal(value, plugin || ':' || name) FROM plugins_secrets WHERE plugin = ?1",
    )?;
    let found = query.query_map([id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn forget_secrets(connection: &Connection, id: &PluginId) -> Result<()> {
    connection.execute("DELETE FROM plugins_secrets WHERE plugin = ?1", [id.as_str()])?;
    Ok(())
}

pub(crate) fn save_secret(
    connection: &Connection,
    id: &PluginId,
    name: &str,
    value: Option<&str>,
) -> Result<()> {
    connection
        .execute("DELETE FROM plugins_secrets WHERE plugin = ?1 AND name = ?2", params![id.as_str(), name])?;
    if let Some(value) = value {
        let sql =
            "INSERT INTO plugins_secrets (plugin, name, value) VALUES (?1, ?2, seal(?3, ?1 || ':' || ?2))";
        connection.execute(sql, params![id.as_str(), name, value])?;
    }
    Ok(())
}
