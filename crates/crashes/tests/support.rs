use std::{path::Path, sync::Arc, time::Duration};

use huxflux_blackbox::{About, Blackbox};
use huxflux_crashes::{CrashesListener, Here};
use huxflux_kernel::CrashId;
use huxflux_machines::Listener;
use huxflux_protocol::{CrashEnd, CrashReport, CrashedPart};
use huxflux_store::Clock;
use huxflux_testkit::{Hub, hub_with_clock};
use tempfile::TempDir;

pub(crate) const MINUTE: Duration = Duration::from_mins(1);
/// The hub knows it, and no pattern does.
pub(crate) const SECRET: &str = "planted words";

struct Rest;

impl Listener for Rest {
    fn received(
        &self,
        _: &mut huxflux_store::Tx<'_>,
        _: huxflux_kernel::MachineId,
        _: &huxflux_protocol::RunnerEvent,
    ) -> huxflux_kernel::Result<()> {
        Ok(())
    }
}

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) clock: Clock,
    pub(crate) here: Here,
    _home: TempDir,
}

pub(crate) fn here(home: &Path) -> Here {
    let about = About {
        computer: "desk".into(),
        version: "1".into(),
        system: "Linux".into(),
        user_home: Some("/home/annalena".into()),
    };
    let secrets = Arc::new(|_: &rusqlite::Connection| Ok(vec![SECRET.to_owned()]));
    Here { blackbox: Blackbox::new(home, about), log: None, secrets }
}

impl World {
    pub(crate) fn new() -> Self {
        let clock = Clock::stopped_at("2026-01-01T12:00:00Z".parse().unwrap());
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_crashes::MIGRATIONS,
        ];
        let home = TempDir::new().unwrap();
        let here = here(home.path());
        let listener = CrashesListener { first: Rest, here: here.clone() };
        Self { hub: hub_with_clock(&migrations, |_| listener, clock.clone()), clock, here, _home: home }
    }

    pub(crate) fn report(&self, part: CrashedPart) -> CrashReport {
        CrashReport {
            id: CrashId::generate(),
            part,
            plugin: None,
            computer: "laptop".into(),
            at_ms: self.clock.now().as_millisecond(),
            version: "1".into(),
            system: "macOS".into(),
            ended: CrashEnd { code: None, signal: Some(9), text: "ended by signal 9".into() },
            panic: None,
            lately: 1,
            log: vec![format!("the last line with {SECRET}")],
        }
    }

    pub(crate) async fn told(&self) -> Vec<(String, u32)> {
        let now_ms = self.clock.now().as_millisecond();
        let told = self.hub.read(move |connection| huxflux_crashes::worth_telling(connection, now_ms)).await;
        told.into_iter().map(|series| (series.computer, series.count)).collect()
    }
}
