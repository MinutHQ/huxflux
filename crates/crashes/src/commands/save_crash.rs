use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::CrashReport;
use huxflux_store::{NewEvent, Tx};

use crate::{
    crashes_events::CrashEvent,
    crashes_model::{Crash, DAY_MS, SERIES_MS, check},
    crashes_store,
};

/// Of each machine.
const MOST: u32 = 50;
const KEPT_MS: i64 = 90 * DAY_MS;

/// Each report counts once, however often it arrives. `machine` is missing for the hub's own computer.
pub fn save_crash(tx: &mut Tx<'_>, machine: Option<MachineId>, mut report: CrashReport) -> Result<()> {
    check(&report)?;
    let now_ms = tx.now().as_millisecond();
    // The clock of another computer can be wrong.
    report.at_ms = report.at_ms.min(now_ms);
    if report.at_ms < now_ms - KEPT_MS || crashes_store::is_known(tx.connection(), report.id)? {
        return Ok(());
    }
    let series = crashes_store::series(tx.connection(), machine, &report, report.at_ms - SERIES_MS)?;
    let series = series.unwrap_or_else(|| report.id.to_string());
    crashes_store::add(tx.connection(), machine, &report, &series)?;
    crashes_store::trim(tx.connection(), machine, MOST, now_ms - KEPT_MS)?;
    let topic = format!("crash:{}", report.id);
    tx.publish(NewEvent::new(topic, None, &CrashEvent::Reported(Crash { machine, report }.into()))?)
}
