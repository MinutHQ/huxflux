use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::LimitPool;
use rusqlite::{Connection, params};

use crate::{usage_limits::AccountLimits, usage_store::id};

/// False if the harness said the same before. Then only the time changes.
pub(crate) fn save(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
    pools: &[LimitPool],
    now_ms: i64,
) -> Result<bool> {
    let (machine, pools) = (machine.to_string(), serde_json::to_string(pools)?);
    let sql = "SELECT EXISTS (SELECT 1 FROM usage_limits WHERE machine = ?1 AND harness = ?2 AND pools = ?3)";
    let is_known: bool = connection.query_row(sql, [&machine, harness, &pools], |row| row.get(0))?;
    connection.execute(
        "INSERT OR REPLACE INTO usage_limits (machine, harness, pools, reported_at_ms) VALUES (?1, ?2, ?3, ?4)",
        params![machine, harness, pools, now_ms],
    )?;
    Ok(!is_known)
}

pub(crate) fn all(connection: &Connection) -> Result<Vec<AccountLimits>> {
    let mut statement = connection.prepare_cached("SELECT * FROM usage_limits ORDER BY machine, harness")?;
    let rows = statement.query_map([], |row| {
        let account = AccountLimits::new(id(row, "machine")?, row.get("harness")?);
        Ok((account, row.get::<_, String>("pools")?, row.get("reported_at_ms")?))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (account, pools, reported_at_ms) = row?;
        all.push(AccountLimits { pools: serde_json::from_str(&pools)?, reported_at_ms, ..account });
    }
    Ok(all)
}
