use huxflux_kernel::{CrashId, Error, MachineId, Result};
use huxflux_protocol::{CrashReport, CrashedPart};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::crashes_model::{Crash, Series};

fn part(part: CrashedPart) -> Result<String> {
    Ok(serde_json::to_string(&part)?)
}

fn owner(machine: Option<MachineId>) -> String {
    machine.map(|machine| machine.to_string()).unwrap_or_default()
}

fn machine(text: &str) -> Result<Option<MachineId>> {
    if text.is_empty() { Ok(None) } else { text.parse().map(Some).map_err(Error::internal) }
}

pub(crate) fn is_known(connection: &Connection, id: CrashId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM crashes WHERE id = ?1)";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

/// That of the newest crash of the same part, if it came after `since_ms`. Deleted ones count too.
pub(crate) fn series(
    connection: &Connection,
    of: Option<MachineId>,
    report: &CrashReport,
    since_ms: i64,
) -> Result<Option<String>> {
    let sql = "SELECT series FROM crashes WHERE machine = ?1 AND part = ?2 AND plugin = ?3
               AND at_ms BETWEEN ?4 AND ?5 ORDER BY at_ms DESC LIMIT 1";
    let plugin = report.plugin.as_deref().unwrap_or_default();
    let given = params![owner(of), part(report.part)?, plugin, since_ms, report.at_ms];
    Ok(connection.query_row(sql, given, |row| row.get(0)).optional()?)
}

pub(crate) fn add(
    connection: &Connection,
    of: Option<MachineId>,
    report: &CrashReport,
    series: &str,
) -> Result<()> {
    connection.execute(
        "INSERT INTO crashes (id, machine, part, plugin, at_ms, series, report)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            report.id.to_string(),
            owner(of),
            part(report.part)?,
            report.plugin.as_deref().unwrap_or_default(),
            report.at_ms,
            series,
            serde_json::to_string(report)?,
        ],
    )?;
    Ok(())
}

/// Keeps the newest of each machine, and forgets everything from before `since_ms`.
pub(crate) fn trim(connection: &Connection, of: Option<MachineId>, most: u32, since_ms: i64) -> Result<()> {
    let sql = "UPDATE crashes SET report = NULL WHERE machine = ?1 AND report IS NOT NULL AND id NOT IN
               (SELECT id FROM crashes WHERE machine = ?1 AND report IS NOT NULL ORDER BY at_ms DESC, id DESC LIMIT ?2)";
    connection.execute(sql, params![owner(of), most])?;
    connection.execute("DELETE FROM crashes WHERE at_ms < ?1", [since_ms])?;
    Ok(())
}

fn saved(row: &Row<'_>) -> rusqlite::Result<(String, String)> {
    Ok((row.get(0)?, row.get(1)?))
}

fn read((owner, report): (String, String)) -> Result<Crash> {
    Ok(Crash { machine: machine(&owner)?, report: serde_json::from_str(&report)? })
}

/// The newest first.
pub(crate) fn crashes(connection: &Connection) -> Result<Vec<Crash>> {
    let sql = "SELECT machine, report FROM crashes WHERE report IS NOT NULL ORDER BY at_ms DESC, id DESC";
    let mut statement = connection.prepare_cached(sql)?;
    statement.query_map([], saved)?.map(|row| read(row?)).collect()
}

pub(crate) fn crash(connection: &Connection, id: CrashId) -> Result<Option<Crash>> {
    let sql = "SELECT machine, report FROM crashes WHERE id = ?1 AND report IS NOT NULL";
    connection.query_row(sql, [id.to_string()], saved).optional()?.map(read).transpose()
}

pub(crate) fn delete(connection: &Connection, id: CrashId) -> Result<()> {
    connection.execute("UPDATE crashes SET report = NULL WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// Those that go on after `since_ms` and of which there still is a report.
pub(crate) fn all_series(connection: &Connection, since_ms: i64) -> Result<Vec<Series>> {
    // With `max`, the other columns are those of the newest row.
    let sql = "SELECT series, machine, part, count(*), min(at_ms), max(at_ms),
                      (SELECT report ->> '$.computer' FROM crashes AS one
                       WHERE one.series = crashes.series AND report IS NOT NULL ORDER BY at_ms DESC LIMIT 1)
               FROM crashes GROUP BY series HAVING max(at_ms) > ?1 AND count(report) > 0 ORDER BY 5";
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map([since_ms], |row| {
        let texts: (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        Ok((texts, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?))
    })?;
    rows.map(|row| {
        let ((series, owner, part), count, first_ms, last_ms, computer) = row?;
        let id = series.parse().map_err(Error::internal)?;
        let part = serde_json::from_str(&part)?;
        Ok(Series { id, machine: machine(&owner)?, part, computer, count, first_ms, last_ms })
    })
    .collect()
}
