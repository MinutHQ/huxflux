use huxflux_kernel::{CrashId, Error, Result};
use huxflux_machines::machines;
use rusqlite::Connection;

use crate::{
    crashes_model::{Crash, CrashSummary, DAY_MS, Series},
    crashes_store,
};

/// After that, nobody needs to be told any more.
const NEWS_MS: i64 = 7 * DAY_MS;

/// The newest first.
pub fn crashes(connection: &Connection) -> Result<Vec<CrashSummary>> {
    Ok(crashes_store::crashes(connection)?.into_iter().map(CrashSummary::from).collect())
}

pub fn crash(connection: &Connection, id: CrashId) -> Result<Crash> {
    let gone = || Error::not_found("crash_not_found", "There is no such report. It may have been deleted.");
    crashes_store::crash(connection, id)?.ok_or_else(gone)
}

/// What the user should hear about without looking, with the names that they gave their machines.
pub fn worth_telling(connection: &Connection, now_ms: i64) -> Result<Vec<Series>> {
    let all = crashes_store::all_series(connection, now_ms - NEWS_MS)?;
    let mut told: Vec<_> = all.into_iter().filter(Series::is_worth_telling).collect();
    if told.iter().any(|series| series.machine.is_some()) {
        let machines = machines(connection)?;
        for series in &mut told {
            if let Some(machine) = machines.iter().find(|machine| Some(machine.id) == series.machine) {
                series.computer.clone_from(&machine.name);
            }
        }
    }
    Ok(told)
}
