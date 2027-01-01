use huxflux_kernel::{AgentId, Result};
use rusqlite::{Connection, params, types::Type};

use crate::sites_model::AllowedSite;

pub(crate) fn sites(connection: &Connection, agent: AgentId) -> Result<Vec<AllowedSite>> {
    let sql =
        "SELECT site, machine, allowed_at_ms FROM sites_allowed WHERE agent = ?1 ORDER BY site, machine";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([agent.to_string()], |row| {
        let machine = row.get::<_, String>(1)?.parse();
        let machine = machine
            .map_err(|error| rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(error)))?;
        Ok(AllowedSite { site: row.get(0)?, machine, allowed_at_ms: row.get(2)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save(connection: &Connection, agent: AgentId, site: &AllowedSite) -> Result<()> {
    connection.execute(
        "INSERT INTO sites_allowed (agent, machine, site, allowed_at_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO NOTHING",
        params![agent.to_string(), site.machine.to_string(), site.site, site.allowed_at_ms],
    )?;
    Ok(())
}

/// Whether there was anything to forget.
pub(crate) fn remove(connection: &Connection, agent: AgentId, site: &str) -> Result<bool> {
    let sql = "DELETE FROM sites_allowed WHERE agent = ?1 AND site = ?2";
    Ok(connection.execute(sql, params![agent.to_string(), site])? > 0)
}
