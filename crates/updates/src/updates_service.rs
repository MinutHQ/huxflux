//! Looks for new versions, changes the hub to one, and has the machines follow.

use std::time::Duration;

use futures_util::future::join_all;
use huxflux_agents::agents_at_work;
use huxflux_kernel::{MachineId, Result, Service};
use huxflux_machines::{Live, machines};
use huxflux_protocol::{MachineUpdate, UPDATE_MACHINE, UpdateMachine, UpdateStep};
use huxflux_releases::{Order, Version, target};
use huxflux_store::{Store, Tx};
use jiff::Timestamp;
use tokio::{
    sync::broadcast::error::RecvError,
    time::{interval, sleep},
};
use tokio_util::sync::CancellationToken;

use crate::{
    updates_going::{Updates, changed},
    updates_model::{Automatic, Choices, Found, FoundRelease, Wanted, When},
    updates_store,
};

const LOOK_EVERY: Duration = Duration::from_hours(6);
/// After something failed, if nobody asks.
const TRY_AGAIN: Duration = Duration::from_hours(1);
/// For an update that nobody asked for, after it was released.
const LONGEST_WAIT: Duration = Duration::from_hours(24);
/// Until it looks whether an agent still works.
const WAIT: Duration = Duration::from_secs(3);
/// Until clients that heard of the change have asked what it is. Then the hub is away for a while.
const TO_HEAR: Duration = Duration::from_millis(500);
const REST: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_secs(10);

pub struct UpdatesService {
    pub store: Store,
    pub live: Live,
    pub updates: Updates,
    /// Nothing is tried by itself before this, in Unix time.
    pub not_before_ms: i64,
}

struct Saved {
    choices: Choices,
    found: Option<Found>,
    wanted: Option<Wanted>,
    own: Option<FoundRelease>,
}

#[async_trait::async_trait]
impl Service for UpdatesService {
    fn name(&self) -> &'static str {
        "updates"
    }

    async fn run(mut self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        let updates = self.updates.clone();
        loop {
            let passing = self.pass();
            let Some(passed) = stop.run_until_cancelled(passing).await else { return Ok(()) };
            let wait = passed.unwrap_or_else(|error| {
                tracing::error!("looking after updates failed: {error}");
                REST
            });
            let machine_came = async {
                loop {
                    match events.recv().await {
                        Ok(event) if event.kind != "machine.connected" => {}
                        Err(RecvError::Closed) => std::future::pending().await,
                        _ => return,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = updates.0.wake.notified() => {}
                () = machine_came => {}
                () = sleep(wait) => {}
            }
        }
    }
}

impl UpdatesService {
    /// Does what can be done now, and returns when to do this again.
    pub async fn pass(&mut self) -> Result<Duration> {
        self.remember_own().await?;
        if self.is_time_to_look().await?
            && let Err(error) = self.updates.look(&self.store).await
        {
            tracing::info!("there is no news about updates: {error}");
            self.later();
        }
        let programs = &self.updates.0.ways.programs;
        let (ended, is_tried) = (programs.outcome().await, programs.attempt().await.is_some());
        self.updates.now().ended = ended.map(|ended| ended.at);
        let hub = self.change_hub().await;
        self.updates.tell(&self.store).await?;
        let machines = self.change_machines().await?;
        self.updates.tell(&self.store).await?;
        let wait = if is_tried { WAIT } else { REST };
        Ok(hub?.min(machines).min(wait))
    }

    async fn saved(&self) -> Result<Saved> {
        let read = |connection: &rusqlite::Connection| {
            Ok(Saved {
                choices: updates_store::choices(connection)?,
                found: updates_store::found(connection)?,
                wanted: updates_store::wanted(connection)?,
                own: updates_store::own(connection)?,
            })
        };
        self.store.read(read).await
    }

    /// The release that this hub came with is soon replaced by the next one that is found.
    async fn remember_own(&self) -> Result<()> {
        let Saved { found, own, .. } = self.saved().await?;
        let found = found.and_then(|found| found.release);
        let Some(found) = found.filter(|found| found.version == *self.updates.version()) else {
            return Ok(());
        };
        if own.as_ref() == Some(&found) {
            return Ok(());
        }
        self.store.write(move |tx| updates_store::save_own(tx.connection(), &found)).await
    }

    async fn is_time_to_look(&self) -> Result<bool> {
        let Saved { choices, found, .. } = self.saved().await?;
        let now = self.store.clock.now();
        if self.updates.0.ways.source.is_none()
            || choices.automatic(self.updates.version()) == Automatic::Nothing
            || now.as_millisecond() < self.not_before_ms
        {
            return Ok(false);
        }
        let found = found.filter(|found| found.channel == choices.channel(self.updates.version()));
        Ok(found.is_none_or(|found| passed(found.at_ms, now) >= LOOK_EVERY))
    }

    fn later(&mut self) {
        let later = TRY_AGAIN.as_millis().try_into().unwrap_or(i64::MAX);
        self.not_before_ms = self.store.clock.now().as_millisecond().saturating_add(later);
    }

    /// Changes this hub, if there is something newer and the user wants it, or has left it to the hub.
    async fn change_hub(&mut self) -> Result<Duration> {
        let Some((next, _)) = self.next().await? else {
            self.updates.now().step = None;
            return Ok(REST);
        };
        let downloaded = tokio::select! {
            downloaded = self.download(&next) => downloaded,
            stopped = self.taken_back(&next) => stopped,
        };
        if let Err(error) = downloaded {
            tracing::warn!("version {} can't be installed: {error}", next.version);
            self.later();
            self.updates.failed(&error);
            // Otherwise it would try that again and again.
            self.forget_wanted().await?;
            return Ok(REST);
        }
        // Meanwhile the user may have taken it back, or wanted it at another time.
        let still = self.next().await?.filter(|(still, _)| *still == next);
        let Some((next, when)) = still else {
            self.updates.now().step = None;
            // Also if it was so short that nobody was told of a download: clients that asked have seen it.
            self.store.write(changed).await?;
            return Ok(Duration::ZERO);
        };
        let agents = self.store.read(agents_at_work).await?;
        if when == When::Idle && agents > 0 {
            self.updates.now().step = Some(UpdateStep::Waiting { agents, programs: 0 });
            return Ok(WAIT);
        }
        self.updates.now().step = Some(UpdateStep::Starting);
        self.updates.tell(&self.store).await?;
        sleep(TO_HEAR).await;
        (self.updates.0.ways.order)(Order::Switch(next.version));
        Ok(REST)
    }

    async fn next(&self) -> Result<Option<(FoundRelease, When)>> {
        if self.updates.cannot().is_some() {
            return Ok(None);
        }
        let Saved { choices, found, wanted, .. } = self.saved().await?;
        let found = found.filter(|found| found.channel == choices.channel(self.updates.version()));
        let newest = found.and_then(|found| found.release);
        let newest = newest.filter(|newest| newest.version > *self.updates.version());
        // The user saw another version when they asked. One that the hub has still matters to its machines.
        let is_over = |wanted: &Wanted| {
            wanted.version > *self.updates.version()
                && newest.as_ref().is_none_or(|newest| newest.version != wanted.version)
        };
        if wanted.as_ref().is_some_and(is_over) {
            self.forget_wanted().await?;
        }
        let Some(newest) = newest else { return Ok(None) };
        let last = self.updates.0.ways.programs.outcome().await;
        let failed = last.filter(|last| last.problem.is_some() && last.attempt.to == newest.version);
        let failed_at = failed.map(|last| last.at.as_millisecond());
        if let Some(wanted) = wanted.filter(|wanted| wanted.version == newest.version) {
            if failed_at.is_none_or(|failed| failed < wanted.at_ms) {
                return Ok(Some((newest, wanted.when)));
            }
            self.forget_wanted().await?;
        }
        let now_ms = self.store.clock.now().as_millisecond();
        let by_itself = choices.automatic(self.updates.version()) == Automatic::Install
            && failed_at.is_none()
            && now_ms >= self.not_before_ms;
        // Nobody should lose anything, but a hub where somebody always works has to change too.
        let waited = passed(newest.released_at_ms, self.store.clock.now()) >= LONGEST_WAIT;
        Ok(by_itself.then_some((newest, if waited { When::Now } else { When::Idle })))
    }

    async fn download(&self, next: &FoundRelease) -> Result<()> {
        let ways = &self.updates.0.ways;
        let Some(source) = &ways.source else { return Ok(()) };
        let release = source.read(&next.signed)?;
        let size = release.programs.get(&target()).map_or(0, |program| program.size);
        let has_come = |done| {
            self.updates.now().step = Some(UpdateStep::Downloading { done, size });
        };
        let telling = async {
            let mut second = interval(Duration::from_secs(1));
            loop {
                second.tick().await;
                if let Err(error) = self.updates.tell(&self.store).await {
                    tracing::debug!("how far the update is can't be told: {error}");
                }
            }
        };
        tokio::select! {
            added = ways.programs.add(source, &release, has_come) => added,
            never = telling => never,
        }
    }

    /// Returns when nobody wants this download any more. What has come completely is soon ready, so that goes on.
    async fn taken_back(&self, next: &FoundRelease) -> Result<()> {
        loop {
            self.updates.0.wake.notified().await;
            let step = self.updates.now().step.clone();
            let is_coming = matches!(step, Some(UpdateStep::Downloading { done, size }) if done < size);
            if is_coming && self.next().await?.is_none_or(|(still, _)| still != *next) {
                return Ok(());
            }
        }
    }

    async fn forget_wanted(&self) -> Result<()> {
        let forget = |tx: &mut Tx<'_>| {
            if updates_store::forget_wanted(tx.connection())? { changed(tx) } else { Ok(()) }
        };
        self.store.write(forget).await
    }

    /// Those that have an older version than this hub.
    async fn change_machines(&self) -> Result<Duration> {
        let own = self.updates.version().clone();
        let Saved { wanted, own: release, .. } = self.saved().await?;
        let all = self.store.read(machines).await?;
        let older = all.into_iter().filter(|machine| {
            let version = machine.version.as_ref().and_then(|version| version.parse::<Version>().ok());
            machine.connected && version.is_some_and(|version| version < own)
        });
        let question = UpdateMachine {
            version: own.to_string(),
            release: release.filter(|release| release.version == own).map(|release| release.signed),
            spare_programs: !wanted.is_some_and(|wanted| wanted.version == own && wanted.when == When::Now),
        };
        let asked = older.map(|machine| self.ask(machine.id, &question));
        let machines = join_all(asked).await;
        let wait = if machines.iter().any(|(_, update)| update.step.is_some()) { WAIT } else { REST };
        self.updates.now().machines = machines.into_iter().collect();
        Ok(wait)
    }

    async fn ask(&self, machine: MachineId, question: &UpdateMachine) -> (MachineId, MachineUpdate) {
        let answer = self.live.ask::<MachineUpdate>(machine, UPDATE_MACHINE, question, PATIENCE).await;
        let update = answer.unwrap_or_else(|error| {
            let problem = match error.code() {
                "unknown_question" => {
                    "The version there is too old to update itself. Install it again there."
                }
                _ => error.message(),
            };
            MachineUpdate { step: None, problem: Some(problem.to_owned()) }
        });
        (machine, update)
    }
}

fn passed(since_ms: i64, now: Timestamp) -> Duration {
    Duration::from_millis(now.as_millisecond().saturating_sub(since_ms).try_into().unwrap_or(0))
}
