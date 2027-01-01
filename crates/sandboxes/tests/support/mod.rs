use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{Error, MachineId, ProfileId, Result, SandboxId, Service};
use huxflux_machines::{Listener, pair_machine, send_command};
use huxflux_policy::Caller;
use huxflux_profiles::{ProfileContent, create_profile};
use huxflux_protocol::{Ability, AccessLevel, Network, RunnerEvent, RunsIn, START_TURN};
use huxflux_sandboxes::{
    Abilities, Blueprint, Door, Found, Kinds, NewSandbox, Sandbox, SandboxKind, SandboxesService, Saving,
    Surroundings, create_sandbox, sandboxes, set_saving_for_all,
};
use huxflux_store::{Clock, NewEvent, Store, Tx};
use huxflux_testkit::{Hub, hub_with_clock};
use rusqlite::Connection;
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

/// A service that does everything for its limits, and forgets files.
fn cloud() -> Abilities {
    let can = vec![Ability::ChosenHosts, Ability::ChosenPorts, Ability::HiddenCredentials];
    Abilities { runs_in: RunsIn::CloudSandbox, can, longest_minutes: Some(600) }
}

struct Nobody;

impl Listener for Nobody {
    fn received(&self, _: &mut Tx<'_>, _: MachineId, _: &RunnerEvent) -> Result<()> {
        Ok(())
    }
}

/// Remembers what it was asked, and does as if.
#[derive(Clone, Default)]
pub(crate) struct Pretend(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    abilities: Option<Abilities>,
    made: BTreeMap<SandboxId, bool>,
    asked: Vec<String>,
    last: Option<Blueprint>,
    problem: Option<String>,
    /// It does what it was asked, but its answer gets lost.
    loses_answers: bool,
    /// It can't say what there is.
    is_blind: bool,
    door: Option<String>,
    unsaved: Option<String>,
    /// Since when nobody uses it. Somebody does if it is missing.
    quiet: Option<i64>,
    /// Whether a program still runs. Nobody knows if it is missing.
    still_runs: Option<bool>,
    /// It goes on after it was told to stop.
    never_stops: bool,
    /// It does what it was asked, but then answers with this error.
    after: Option<&'static str>,
    /// Work that comes between the last look at it and its pause.
    surprise: Option<Store>,
    /// The next time it is asked what there is, it waits here.
    slow: Option<Slow>,
    /// For each answer of the service, whether copies of the work were needed.
    settled: Vec<bool>,
}

/// A service that takes its time to answer.
#[derive(Clone, Default)]
pub(crate) struct Slow {
    pub(crate) was_asked: Arc<Notify>,
    pub(crate) may_answer: Arc<Notify>,
}

impl Pretend {
    pub(crate) fn be_slow(&self) -> Slow {
        self.0.lock().unwrap().slow.insert(Slow::default()).clone()
    }

    fn try_to(&self, what: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push(what.into());
        state.unsaved.clone().map_or(Ok(()), |why| Err(Error::conflict("unsaved", why)))
    }

    pub(crate) fn rest(&self, quiet: Option<i64>, still_runs: Option<bool>) {
        let mut state = self.0.lock().unwrap();
        (state.quiet, state.still_runs) = (quiet, still_runs);
    }

    pub(crate) fn never_stop(&self, yes: bool) {
        self.0.lock().unwrap().never_stops = yes;
    }

    pub(crate) fn fail_after(&self, code: Option<&'static str>) {
        self.0.lock().unwrap().after = code;
    }

    pub(crate) fn settled(&self) -> Vec<bool> {
        std::mem::take(&mut self.0.lock().unwrap().settled)
    }

    pub(crate) fn surprise(&self, store: Store) {
        self.0.lock().unwrap().surprise = Some(store);
    }

    pub(crate) fn keep_files(&self) {
        self.0.lock().unwrap().abilities.as_mut().unwrap().can.push(Ability::KeptFiles);
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().asked)
    }

    pub(crate) fn last(&self) -> Blueprint {
        self.0.lock().unwrap().last.clone().unwrap()
    }

    pub(crate) fn fail(&self, problem: Option<&str>) {
        self.0.lock().unwrap().problem = problem.map(Into::into);
    }

    pub(crate) fn lose_answers(&self, yes: bool) {
        self.0.lock().unwrap().loses_answers = yes;
    }

    pub(crate) fn go_blind(&self, yes: bool) {
        self.0.lock().unwrap().is_blind = yes;
    }

    /// Why the hub can't be reached from elsewhere.
    pub(crate) fn close_door(&self, why: Option<&str>) {
        self.0.lock().unwrap().door = why.map(Into::into);
    }

    /// Why work in it can't be saved.
    pub(crate) fn keep_unsaved(&self, why: Option<&str>) {
        self.0.lock().unwrap().unsaved = why.map(Into::into);
    }

    /// It ends by itself, as if the service took it away.
    pub(crate) fn vanish(&self) {
        self.0.lock().unwrap().made.clear();
    }

    pub(crate) fn count(&self) -> usize {
        self.0.lock().unwrap().made.len()
    }

    /// As if it was made before this hub started.
    pub(crate) fn make(&self, id: SandboxId, is_running: bool) {
        self.0.lock().unwrap().made.insert(id, is_running);
    }
}

#[async_trait::async_trait]
impl SandboxKind for Pretend {
    fn name(&self) -> &'static str {
        "pretend"
    }

    fn title(&self) -> &'static str {
        "Pretend"
    }

    fn abilities(&self) -> Abilities {
        self.0.lock().unwrap().abilities.clone().unwrap_or_else(Abilities::local)
    }

    async fn check(&self) -> std::result::Result<(), String> {
        Ok(())
    }

    async fn start(&self, blueprint: &Blueprint) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let code = blueprint.home.as_ref().and_then(|home| home.code.as_ref());
        let is_new = blueprint.token.is_some() || code.is_some();
        state.asked.push(format!("start {}", if is_new { "new" } else { "again" }));
        state.last = Some(blueprint.clone());
        if let Some(problem) = &state.problem {
            return Err(Error::conflict("pretend", problem.clone()));
        }
        state.made.insert(blueprint.id, true);
        state.after.map_or(Ok(()), |code| Err(Error::conflict(code, "Gone.")))?;
        if state.loses_answers { Err(Error::conflict("pretend", "No answer.")) } else { Ok(()) }
    }

    async fn stop(&self, id: SandboxId) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push("stop".into());
        if state.never_stops {
            return Err(Error::conflict("pretend", "It goes on."));
        }
        state.made.insert(id, false);
        state.after.map_or(Ok(()), |code| Err(Error::conflict(code, "Gone.")))
    }

    async fn remove(&self, id: SandboxId) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push("remove".into());
        if let Some(problem) = &state.problem {
            return Err(Error::conflict("pretend", problem.clone()));
        }
        state.made.remove(&id);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<Found>> {
        let slow = self.0.lock().unwrap().slow.take();
        if let Some(slow) = slow {
            slow.was_asked.notify_one();
            slow.may_answer.notified().await;
        }
        let state = self.0.lock().unwrap();
        if state.is_blind {
            return Err(Error::conflict("pretend", "Out of order."));
        }
        let found = |(id, is_running): (&_, &_)| Found { id: *id, is_running: *is_running, since_ms: None };
        Ok(state.made.iter().map(found).collect())
    }
}

#[async_trait::async_trait]
impl Surroundings for Pretend {
    async fn door(&self, _: MachineId) -> std::result::Result<Door, String> {
        match self.0.lock().unwrap().door.clone() {
            Some(why) => Err(why),
            None => Ok(Door { address: "https://hub.example".into(), host: "hub.example".parse().unwrap() }),
        }
    }

    fn quiet_since(&self, _: &Connection, _: MachineId) -> Result<Option<i64>> {
        Ok(self.0.lock().unwrap().quiet)
    }

    fn leave(&self, _: &mut Tx<'_>, _: MachineId, _: i64) -> Result<()> {
        self.0.lock().unwrap().asked.push("leave".into());
        Ok(())
    }

    async fn still_runs(&self, _: MachineId) -> Result<bool> {
        let unknown = || Error::conflict("unknown_question", "An old runner.");
        self.0.lock().unwrap().still_runs.ok_or_else(unknown)
    }

    async fn has_unsaved(&self, machine: MachineId) -> Result<bool> {
        let surprise = self.0.lock().unwrap().surprise.take();
        if let Some(store) = surprise {
            let work = move |tx: &mut Tx<'_>| send_command(tx, machine, START_TURN, serde_json::Value::Null);
            store.write(work).await?;
        }
        self.0.lock().unwrap().asked.push("look".into());
        Ok(self.0.lock().unwrap().unsaved.is_some())
    }

    async fn can_save(&self, _: MachineId) -> Result<()> {
        self.try_to("try")
    }

    async fn save_work(&self, _: MachineId) -> Result<()> {
        self.try_to("save")
    }

    async fn copy_work(&self, _: MachineId) -> Result<()> {
        self.try_to("copy")
    }

    async fn settle_copies(&self, _: MachineId, are_needed: bool) -> Result<()> {
        self.0.lock().unwrap().settled.push(are_needed);
        Ok(())
    }
}

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) kind: Pretend,
    /// Moves only by hand.
    pub(crate) clock: Clock,
}

pub(crate) fn new(profile: Option<ProfileId>) -> NewSandbox {
    NewSandbox {
        name: "Box".into(),
        kind: "pretend".into(),
        image: "image".into(),
        level: AccessLevel::Limited,
        profile,
        minutes: None,
        pause_minutes: Some(10),
    }
}

impl World {
    pub(crate) fn new() -> Self {
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
        ];
        let clock = Clock::stopped_at("2026-01-01T00:00:00Z".parse().unwrap());
        Self { hub: hub_with_clock(&migrations, |_| Nobody, clock.clone()), kind: Pretend::default(), clock }
    }

    /// With a kind that isn't on this computer.
    pub(crate) fn cloud() -> Self {
        let world = Self::new();
        world.kind.0.lock().unwrap().abilities = Some(cloud());
        world
    }

    /// Makes the service look again now instead of after its usual wait.
    pub(crate) async fn look(&self) {
        let event = |tx: &mut Tx<'_>| {
            let (topic, data) = ("sandboxes".into(), serde_json::json!({}));
            tx.publish(NewEvent { topic, kind: "sandbox.changed".into(), actor: None, data })
        };
        self.hub.write(event).await.unwrap();
    }

    pub(crate) fn kinds(&self) -> Kinds {
        Kinds::new(vec![Arc::new(self.kind.clone())])
    }

    /// Until the handle is aborted, as if the hub crashed. The services of a `Supervisor` would go on.
    pub(crate) fn serve(&self) -> JoinHandle<()> {
        self.serve_with(self.kinds())
    }

    /// With the kind of a plugin that can be turned on and off.
    pub(crate) fn serve_added(&self) -> watch::Sender<Vec<Arc<dyn SandboxKind>>> {
        let (sender, added) = watch::channel(Vec::new());
        self.serve_with(Kinds::default().with_added(added));
        sender
    }

    fn serve_with(&self, kinds: Kinds) -> JoinHandle<()> {
        let (store, around) = (self.hub.store.clone(), Arc::new(self.kind.clone()));
        let service = SandboxesService { store, kinds, around };
        tokio::spawn(async move { drop(Box::new(service).run(CancellationToken::new()).await) })
    }

    /// The runner in the sandbox that was started last uses its code.
    pub(crate) async fn come(&self) -> (MachineId, String) {
        let code = self.kind.last().home.unwrap().code.unwrap().reveal().to_owned();
        self.hub.write(move |tx| pair_machine(tx, &code, "x")).await.unwrap()
    }

    pub(crate) async fn create(&self, profile: Option<ProfileId>) -> SandboxId {
        let kinds = self.kinds();
        self.hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new(profile))).await.unwrap()
    }

    pub(crate) async fn save_on_delete(&self) {
        let saving = Saving { on_delete: true, on_loss: true };
        self.hub.write(move |tx| set_saving_for_all(tx, Caller::User, saving)).await.unwrap();
    }

    pub(crate) async fn profile(&self, network: Network) -> ProfileId {
        let content = ProfileContent { name: "Own".into(), network, ..ProfileContent::default() };
        self.hub.write(move |tx| create_profile(tx, Caller::User, content)).await.unwrap()
    }

    pub(crate) async fn all(&self) -> Vec<Sandbox> {
        self.hub.read(sandboxes).await
    }

    /// Waits for what the service does.
    pub(crate) async fn until(&self, wanted: impl Fn(&[Sandbox]) -> bool) -> Vec<Sandbox> {
        let mut events = self.hub.store.subscribe();
        let waiting = async {
            loop {
                let all = self.all().await;
                if wanted(&all) {
                    return all;
                }
                events.recv().await.unwrap();
            }
        };
        timeout(Duration::from_secs(20), waiting).await.unwrap()
    }

    pub(crate) async fn until_asked(&self, expected: &[&str]) {
        let mut asked = Vec::new();
        let waiting = async {
            while asked != expected {
                asked.extend(self.kind.asked());
                sleep(Duration::from_millis(5)).await;
            }
        };
        let done = timeout(Duration::from_secs(20), waiting).await;
        assert!(done.is_ok(), "asked for {asked:?} and not for {expected:?}: {:?}", self.all().await);
    }
}
