use std::{path::PathBuf, sync::Arc};

use huxflux_blackbox::{Blackbox, Hide};
use huxflux_kernel::{CrashId, Error, MachineId, Result};
use huxflux_protocol::{CrashEnd, CrashPanic, CrashReport, CrashedPart};
use rusqlite::Connection;
use serde::Serialize;
use utoipa::ToSchema;

/// Crashes that come sooner after each other belong together.
pub(crate) const SERIES_MS: i64 = 60 * 60 * 1000;
pub(crate) const DAY_MS: i64 = 24 * SERIES_MS;
/// A machine elsewhere can send what it wants.
const MOST_LINES: usize = 200;
const LONGEST_NAME: usize = 200;
/// A single crash of a runner is over in a second, and agents go on. This many are a problem.
const AGAIN_AND_AGAIN: u32 = 3;

/// A report, without what it takes to find the mistake.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct CrashSummary {
    pub id: CrashId,
    /// Missing for the hub's own computer.
    pub machine: Option<MachineId>,
    pub part: CrashedPart,
    /// Which one, if it was a plugin.
    pub plugin: Option<String>,
    /// The name of the computer.
    pub computer: String,
    pub at_ms: i64,
    /// Of Huxflux.
    pub version: String,
    pub ended: CrashEnd,
    /// How often this part ended unexpectedly in the 24 hours before, with this time.
    pub lately: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Crash {
    /// Missing for the hub's own computer.
    pub machine: Option<MachineId>,
    #[serde(flatten)]
    pub report: CrashReport,
}

impl From<Crash> for CrashSummary {
    fn from(Crash { machine, report }: Crash) -> Self {
        let CrashReport { id, part, plugin, computer, at_ms, version, ended, lately, .. } = report;
        Self { id, machine, part, plugin, computer, at_ms, version, ended, lately }
    }
}

/// Crashes of one part that came soon after each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    /// Of the first one.
    pub id: CrashId,
    pub machine: Option<MachineId>,
    pub part: CrashedPart,
    pub computer: String,
    pub count: u32,
    pub first_ms: i64,
    pub last_ms: i64,
}

impl Series {
    /// Whether the hub itself was away.
    pub const fn is_hub(&self) -> bool {
        self.machine.is_none() && matches!(self.part, CrashedPart::Hub | CrashedPart::Main)
    }

    /// A plugin says itself in the app that it doesn't run.
    pub(crate) const fn is_worth_telling(&self) -> bool {
        self.is_hub() || (self.count >= AGAIN_AND_AGAIN && !matches!(self.part, CrashedPart::Plugin))
    }
}

/// Passwords and keys that the hub knows, so that no report has one.
pub type Secrets = Arc<dyn Fn(&Connection) -> Result<Vec<String>> + Send + Sync>;

/// What is saved on the hub's own computer.
#[derive(Clone)]
pub struct Here {
    pub blackbox: Blackbox,
    /// What the hub and the runner write while they run, if that goes to a file.
    pub log: Option<PathBuf>,
    pub secrets: Secrets,
}

impl Here {
    pub(crate) fn hide(&self, connection: &Connection) -> Result<Hide> {
        Ok(Hide::new(self.blackbox.about.user_home.as_deref(), &(self.secrets)(connection)?))
    }

    /// Takes secrets out again, because the process that saved it didn't know every one.
    pub(crate) fn clean(&self, report: CrashReport, connection: &Connection) -> CrashReport {
        match self.hide(connection) {
            Ok(hide) => hidden(report, &hide),
            Err(error) => {
                tracing::warn!("a report about a crash is kept without its log: {error}");
                // It could have one that nobody can look for now.
                let panic = report.panic.map(|CrashPanic { place, .. }| CrashPanic {
                    message: "Not kept, because the saved secrets can't be read.".into(),
                    place,
                });
                CrashReport { panic, log: Vec::new(), ..report }
            }
        }
    }
}

fn hidden(report: CrashReport, hide: &Hide) -> CrashReport {
    let panic = report.panic.map(|CrashPanic { message, place }| CrashPanic {
        message: hide.lines(message.lines()).join("\n"),
        place: hide.line(&place),
    });
    CrashReport {
        ended: CrashEnd { text: hide.line(&report.ended.text), ..report.ended },
        panic,
        log: hide.lines(report.log),
        ..report
    }
}

pub(crate) fn check(report: &CrashReport) -> Result<()> {
    let names = [&report.computer, &report.version, &report.system, &report.ended.text];
    let names = names.into_iter().chain(&report.plugin);
    let is_small = names.into_iter().all(|name| name.len() <= 3 * LONGEST_NAME)
        && report.log.len() <= MOST_LINES
        && report.panic.as_ref().is_none_or(|panic| panic.message.len() <= 64 * 1024);
    if is_small { Ok(()) } else { Err(Error::invalid("too_large", "A report about a crash is too large.")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_crash_of_the_hub_is_told_and_others_only_when_they_go_on() {
        let machine = Some(MachineId::generate());
        for (machine, part, count, expected) in [
            (None, CrashedPart::Hub, 1, true),
            (None, CrashedPart::Main, 1, true),
            (None, CrashedPart::Runner, 2, false),
            (None, CrashedPart::Runner, 3, true),
            (None, CrashedPart::Plugin, 9, false),
            (machine, CrashedPart::Runner, 2, false),
            (machine, CrashedPart::Runner, 3, true),
            (machine, CrashedPart::Main, 1, false),
        ] {
            let (id, computer) = (CrashId::generate(), String::new());
            let series = Series { id, machine, part, computer, count, first_ms: 0, last_ms: 0 };
            assert_eq!(series.is_worth_telling(), expected, "{series:?}");
        }
    }
}
