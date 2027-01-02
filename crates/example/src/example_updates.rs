//! Plays updates, so that apps can show them without a real release: one that works, and one that goes back.

use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use huxflux_hub::{Updates, Ways};
use huxflux_kernel::Result;
use huxflux_protocol::UpdateMachine;
use huxflux_releases::{Attempt, Key, Order, Outcome, Programs, Source};
use huxflux_runner::Progress;
use huxflux_store::Clock;
use huxflux_testkit::Releases;
use serde_json::json;
use tokio::{sync::mpsc, time::sleep};

use crate::example_hub::Example;

pub(crate) const FIRST: &str = "1.0.0";
const WORKS: &str = "1.1.0";
const GOES_BACK: &str = "1.2.0";
const SIZE: u32 = 12 * 1024 * 1024;

pub(crate) enum Asked {
    Hub(Order),
    /// The machine changes to this version.
    Machine(String),
}

/// What the hub and the machine get for updates.
pub(crate) struct Updating {
    /// How long a download takes. The hub is away for half of it, and then a new version is tried for as long.
    pace: Duration,
    releases: Releases,
    programs: Programs,
    clock: Clock,
    asked: mpsc::UnboundedSender<Asked>,
}

impl Updating {
    pub(crate) async fn new(
        folder: &Path,
        clock: Clock,
        pace: Duration,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<Asked>) {
        let (asked, receiver) = mpsc::unbounded_channel();
        let (releases, programs) = (Releases::slowly(pace).await, Programs::new(folder));
        let updating = Self { pace, releases, programs, clock, asked };
        (Arc::new(updating), receiver)
    }

    fn publish(&self, version: &str) {
        let program = format!("#!/bin/sh\necho 'huxflux {version}'\n");
        // So that there is something to download.
        let large = noise(SIZE);
        self.releases.publish("stable", version, &[("huxflux", program.as_bytes()), ("hux", &large)]);
    }

    pub(crate) fn for_hub(&self, version: &str) -> anyhow::Result<Updates> {
        let failed = |error| anyhow::anyhow!("{error}");
        let key = Key::new(&self.releases.key()).map_err(failed)?;
        let source = Source::new(self.releases.place.clone(), vec![key]).map_err(failed)?;
        let asked = self.asked.clone();
        Ok(Updates::new(Ways {
            version: version.parse()?,
            source: Some(source),
            programs: self.programs.clone(),
            cannot: None,
            order: Arc::new(move |order| {
                asked.send(Asked::Hub(order)).ok();
            }),
        }))
    }

    pub(crate) fn for_machine(&self) -> MachineUpdates {
        MachineUpdates { pace: self.pace, asked: self.asked.clone() }
    }
}

/// It can't be packed, or the download would be small.
fn noise(size: u32) -> Vec<u8> {
    let mut state = 1_u32;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()
    };
    (0..size / 4).flat_map(next).collect()
}

#[derive(Debug)]
pub(crate) struct MachineUpdates {
    pace: Duration,
    asked: mpsc::UnboundedSender<Asked>,
}

#[async_trait::async_trait]
impl huxflux_runner::Updates for MachineUpdates {
    async fn prepare(&self, _: &UpdateMachine, progress: &Progress) -> Result<()> {
        progress.size.store(SIZE.into(), Ordering::Relaxed);
        for part in 1..=10 {
            sleep(self.pace / 10).await;
            progress.done.store(u64::from(SIZE) * part / 10, Ordering::Relaxed);
        }
        Ok(())
    }

    async fn start(&self, version: &str) -> Result<()> {
        self.asked.send(Asked::Machine(version.into())).ok();
        Ok(())
    }

    async fn works(&self) {}
}

/// Only the user decides here, or the first update would be over before anybody looks.
pub(crate) async fn prepare(example: &Example, updating: &Updating) {
    example.client.post("/v1/updates", &json!({ "automatic": "look" })).await;
    updating.publish(WORKS);
    example.client.post("/v1/updates/look", &json!({})).await;
}

/// Does what the program around a real hub does. Ends only if something fails.
pub(crate) async fn play(
    example: &mut Example,
    updating: &Updating,
    mut asked: mpsc::UnboundedReceiver<Asked>,
) -> anyhow::Result<()> {
    let mut version = FIRST.to_owned();
    while let Some(asked) = asked.recv().await {
        match asked {
            Asked::Hub(Order::Switch(next)) => {
                let attempt = Attempt { from: version.parse()?, to: next };
                version = change(example, updating, attempt).await?;
            }
            // The machine here changes by itself.
            Asked::Hub(Order::Finish) => {}
            Asked::Machine(version) => example.change_machine(&version).await?,
        }
    }
    Ok(())
}

/// Returns the version that runs then.
async fn change(example: &mut Example, updating: &Updating, attempt: Attempt) -> anyhow::Result<String> {
    let failed = |error| anyhow::anyhow!("{error}");
    updating.programs.begin(&attempt).await.map_err(failed)?;
    example.stop_hub().await?;
    sleep(updating.pace / 2).await;
    let (from, to) = (attempt.from.to_string(), attempt.to.to_string());
    let problem = (to == GOES_BACK).then(|| format!("Version {to} always fails in the example hub."));
    let outcome = Outcome { attempt, at: updating.clock.now(), problem };
    if outcome.problem.is_some() {
        updating.programs.end(&outcome).await.map_err(failed)?;
        example.start_hub(&from).await?;
        return Ok(from);
    }
    example.start_hub(&to).await?;
    sleep(updating.pace).await;
    updating.publish(GOES_BACK);
    updating.programs.end(&outcome).await.map_err(failed)?;
    Ok(to)
}
