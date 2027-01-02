//! When a machine changes to another version.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use huxflux_agents::{Activity, stop_agent};
use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{
    LIST_PROCESSES, ListProcesses, MachineUpdate, UPDATE_MACHINE, UpdateMachine, UpdateStep,
};
use huxflux_runner::{Progress, Updates};
use serde_json::Value;
use tokio::{
    sync::Semaphore,
    time::{Duration, sleep},
};

use crate::{
    processes::Place,
    support::{FULL, Machine, SOON},
};

#[derive(Debug)]
struct Fake {
    downloads: Semaphore,
    problem: Option<&'static str>,
    started: Mutex<Vec<String>>,
    connected: AtomicUsize,
}

impl Fake {
    fn new(problem: Option<&'static str>) -> Self {
        let (downloads, started) = (Semaphore::new(0), Mutex::default());
        Self { downloads, problem, started, connected: AtomicUsize::new(0) }
    }
}

#[async_trait::async_trait]
impl Updates for Fake {
    async fn prepare(&self, _: &UpdateMachine, progress: &Progress) -> Result<()> {
        progress.size.store(100, Ordering::Relaxed);
        progress.done.store(40, Ordering::Relaxed);
        self.downloads.acquire().await?.forget();
        self.problem.map_or(Ok(()), |problem| Err(Error::conflict("no_program", problem)))
    }

    async fn start(&self, version: &str) -> Result<()> {
        self.started.lock().unwrap().push(version.into());
        Ok(())
    }

    async fn works(&self) {
        self.connected.fetch_add(1, Ordering::Relaxed);
    }
}

async fn machine(problem: Option<&'static str>) -> (Machine, Arc<Fake>) {
    let fake = Arc::new(Fake::new(problem));
    let updates = Arc::clone(&fake);
    (connected(Machine::start("", |setup| setup.updates = Some(updates)).await).await, fake)
}

async fn connected(machine: Machine) -> Machine {
    let all = async || {
        let all = ListProcesses::default();
        machine.hub.live.ask::<Value>(machine.id, LIST_PROCESSES, &all, SOON).await
    };
    while all().await.is_err() {
        sleep(Duration::from_millis(5)).await;
    }
    machine
}

async fn ask(machine: &Machine, spare_programs: bool) -> MachineUpdate {
    let wanted = UpdateMachine { version: "2.0.0".into(), release: None, spare_programs };
    machine.hub.live.ask(machine.id, UPDATE_MACHINE, &wanted, SOON).await.unwrap()
}

/// What it says once the download is over.
async fn prepared(machine: &Machine, fake: &Fake, spare_programs: bool) -> MachineUpdate {
    let downloading = Some(UpdateStep::Downloading { done: 0, size: 0 });
    assert!(ask(machine, spare_programs).await.step.is_some());
    fake.downloads.add_permits(1);
    loop {
        let update = ask(machine, spare_programs).await;
        if update.step != downloading && !matches!(update.step, Some(UpdateStep::Downloading { .. })) {
            return update;
        }
        sleep(Duration::from_millis(5)).await;
    }
}

fn waiting(agents: u32, programs: u32) -> MachineUpdate {
    MachineUpdate { step: Some(UpdateStep::Waiting { agents, programs }), problem: None }
}

const STARTING: MachineUpdate = MachineUpdate { step: Some(UpdateStep::Starting), problem: None };

#[tokio::test]
async fn a_working_agent_is_never_disturbed() {
    let (machine, fake) = machine(None).await;
    assert_eq!(fake.connected.load(Ordering::Relaxed), 1);
    let agent = machine.agent().await;
    machine.say(agent, "wait").await;
    machine.until_activity(agent, Activity::Working).await;
    assert_eq!(prepared(&machine, &fake, false).await, waiting(1, 0));
    assert!(fake.started.lock().unwrap().is_empty());
    machine.hub.write(move |tx| stop_agent(tx, Caller::User, agent)).await.unwrap();
    machine.outcome(agent).await;
    while ask(&machine, false).await != STARTING {
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(fake.started.lock().unwrap().first().unwrap(), "2.0.0");
}

/// The user's server would end without a word. If they asked for the update, they know.
#[tokio::test]
async fn programs_are_spared_unless_the_user_asked_for_it() {
    let fake = Arc::new(Fake::new(None));
    let updates = Arc::clone(&fake);
    let place = Place::new(FULL, |setup| setup.updates = Some(updates)).await;
    let agent = place.machine.agent().await;
    place.machine.say(agent, "leave sleep 300").await;
    place.until(agent, |found| !found.is_empty()).await;
    place.machine.outcome(agent).await;
    let machine = place.machine;
    let update = prepared(&machine, &fake, true).await;
    assert!(
        matches!(update.step, Some(UpdateStep::Waiting { agents: 0, programs: 1.. })),
        "{:?}",
        update.step
    );
    assert_eq!(ask(&machine, false).await, STARTING);
}

#[tokio::test]
async fn why_it_can_not_change_is_said_and_it_goes_on_as_it_is() {
    let (broken, fake) = machine(Some("There is no update for this kind of computer.")).await;
    let update = prepared(&broken, &fake, false).await;
    assert_eq!(update.problem.as_deref(), Some("There is no update for this kind of computer."));
    assert_eq!(ask(&broken, false).await, update, "it isn't downloaded again at once");
    let without = connected(Machine::start("", |_| {}).await).await;
    assert!(ask(&without, false).await.problem.unwrap().contains("can't update itself"));
}
