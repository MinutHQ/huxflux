use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_agents::AgentsListener;
use huxflux_policy::Caller;
use huxflux_releases::{Attempt, Key, Order, Outcome, Programs, Source};
use huxflux_store::Clock;
use huxflux_testkit::{Hub, Releases, hub_with_clock};
use huxflux_updates::{
    InstallUpdate, MIGRATIONS, UpdateState, Updates, UpdatesService, Ways, When, install_update, state,
};
use tempfile::TempDir;

/// When the fake releases were made.
const RELEASED: &str = "2026-01-02T03:04:05Z";
pub(crate) const HOUR: Duration = Duration::from_hours(1);

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) clock: Clock,
    pub(crate) releases: Releases,
    pub(crate) programs: Programs,
    pub(crate) updates: Updates,
    pub(crate) service: UpdatesService,
    orders: Arc<Mutex<Vec<Order>>>,
    _home: TempDir,
}

impl World {
    pub(crate) async fn new() -> Self {
        Self::with(None).await
    }

    pub(crate) async fn with(cannot: Option<&str>) -> Self {
        Self::made(cannot, true, Duration::ZERO).await
    }

    pub(crate) async fn without_a_source() -> Self {
        Self::made(None, false, Duration::ZERO).await
    }

    /// Each download takes some seconds.
    pub(crate) async fn with_a_slow_network() -> Self {
        Self::made(None, true, Duration::from_secs(20)).await
    }

    async fn made(cannot: Option<&str>, has_source: bool, download: Duration) -> Self {
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_files::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            MIGRATIONS,
        ];
        let clock = Clock::stopped_at(RELEASED.parse().unwrap());
        let hub = hub_with_clock(&migrations, |files| AgentsListener::new(files.clone()), clock.clone());
        let (releases, home) = (Releases::slowly(download).await, tempfile::tempdir().unwrap());
        let source = Source::new(releases.place.clone(), vec![Key::new(&releases.key()).unwrap()]).unwrap();
        let (programs, orders) = (Programs::new(home.path()), Arc::new(Mutex::new(Vec::new())));
        let given = Arc::clone(&orders);
        let updates = Updates::new(Ways {
            version: "1.0.0".parse().unwrap(),
            source: has_source.then_some(source),
            programs: programs.clone(),
            cannot: cannot.map(Into::into),
            order: Arc::new(move |order| given.lock().unwrap().push(order)),
        });
        let service = UpdatesService {
            store: hub.store.clone(),
            live: hub.live.clone(),
            updates: updates.clone(),
            not_before_ms: 0,
        };
        Self { hub, clock, releases, programs, updates, service, orders, _home: home }
    }

    pub(crate) fn publish(&self, channel: &str, version: &str) {
        let program = format!("#!/bin/sh\necho 'huxflux {version}'\n");
        self.releases.publish(channel, version, &[("huxflux", program.as_bytes()), ("hux", b"")]);
    }

    /// Returns how long it would wait until the next one.
    pub(crate) async fn pass(&mut self) -> Duration {
        self.service.pass().await.unwrap()
    }

    /// How often clients were told that something is different.
    pub(crate) async fn told(&self) -> usize {
        self.hub.events_about("updates").await.len()
    }

    pub(crate) async fn state(&self) -> UpdateState {
        let (updates, outcome) = (self.updates.clone(), self.programs.outcome().await);
        self.hub.read(move |connection| state(connection, &updates, outcome)).await
    }

    pub(crate) async fn install(&self, version: &str, when: When) -> huxflux_kernel::Result<()> {
        let (updates, new) = (self.updates.clone(), InstallUpdate { version: version.into(), when });
        self.hub.write(move |tx| install_update(tx, Caller::User, &updates, new)).await
    }

    /// What the process around the hub was asked for since the last time.
    pub(crate) fn orders(&self) -> Vec<String> {
        self.orders.lock().unwrap().drain(..).map(|order| order.to_string()).collect()
    }

    /// As that process does after a new version didn't start.
    pub(crate) async fn went_back(&self, version: &str) {
        let attempt = Attempt { from: "1.0.0".parse().unwrap(), to: version.parse().unwrap() };
        let outcome = Outcome { attempt, at: self.clock.now(), problem: Some("It didn't work.".into()) };
        self.programs.end(&outcome).await.unwrap();
    }
}
