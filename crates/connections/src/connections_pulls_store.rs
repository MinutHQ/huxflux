use huxflux_kernel::{ConnectionId, PullId, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::connections_pulls_model::{Known, Ran, Stage};

pub(crate) fn known(connection: &Connection, owner: ConnectionId, pull: PullId) -> Result<Option<Known>> {
    let sql = "SELECT state, checked, result FROM connections_pulls WHERE connection = ?1 AND pull = ?2";
    let read = |row: &rusqlite::Row<'_>| {
        let stage = Stage::read(&row.get::<_, String>("state")?);
        let ran = row.get::<_, Option<String>>("result")?.map(|name| Ran::read(&name));
        Ok(Known { stage, checks: row.get::<_, Option<String>>("checked")?.zip(ran) })
    };
    let ids = [owner.to_string(), pull.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(ids, read).optional()?)
}

pub(crate) fn save(connection: &Connection, owner: ConnectionId, pull: PullId, known: &Known) -> Result<()> {
    let sql = "INSERT INTO connections_pulls (connection, pull, state, checked, result)
               VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (connection, pull)
               DO UPDATE SET state = excluded.state, checked = excluded.checked, result = excluded.result";
    let (commit, ran) = known.checks.as_ref().map(|(commit, ran)| (commit, ran.name())).unzip();
    let values = params![owner.to_string(), pull.to_string(), known.stage.name(), commit, ran];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}
