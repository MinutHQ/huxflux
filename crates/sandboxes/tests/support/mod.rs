use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{Error, MachineId, ProfileId, Result, SandboxId, Supervisor};
use huxflux_machines::Listener;
use huxflux_policy::Caller;
use huxflux_profiles::{ProfileContent, create_profile};
use huxflux_protocol::{Network, RunnerEvent};
use huxflux_sandboxes::{
    Blueprint, Found, Kinds, NewSandbox, Sandbox, SandboxKind, SandboxesService, create_sandbox, sandboxes,
};
use huxflux_store::Tx;
use huxflux_testkit::{Hub, hub};
use tokio::time::{sleep, timeout};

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
    made: BTreeMap<SandboxId, bool>,
    asked: Vec<String>,
    last: Option<Blueprint>,
    problem: Option<String>,
}

impl Pretend {
    pub(crate) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().asked)
    }

    pub(crate) fn last(&self) -> Blueprint {
        self.0.lock().unwrap().last.clone().unwrap()
    }

    pub(crate) fn fail(&self, problem: Option<&str>) {
        self.0.lock().unwrap().problem = problem.map(Into::into);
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

    async fn check(&self) -> std::result::Result<(), String> {
        Ok(())
    }

    async fn start(&self, blueprint: &Blueprint) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push(format!("start {}", if blueprint.token.is_some() { "new" } else { "again" }));
        state.last = Some(blueprint.clone());
        if let Some(problem) = &state.problem {
            return Err(Error::conflict("pretend", problem.clone()));
        }
        state.made.insert(blueprint.id, true);
        Ok(())
    }

    async fn stop(&self, id: SandboxId) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push("stop".into());
        state.made.insert(id, false);
        Ok(())
    }

    async fn remove(&self, id: SandboxId) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        state.asked.push("remove".into());
        state.made.remove(&id);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<Found>> {
        let state = self.0.lock().unwrap();
        Ok(state.made.iter().map(|(id, is_running)| Found { id: *id, is_running: *is_running }).collect())
    }
}

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) kind: Pretend,
}

pub(crate) fn new(profile: Option<ProfileId>) -> NewSandbox {
    NewSandbox { name: "Box".into(), kind: "pretend".into(), image: "image".into(), profile }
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
        Self { hub: hub(&migrations, Nobody), kind: Pretend::default() }
    }

    pub(crate) fn kinds(&self) -> Kinds {
        Kinds::new(vec![Box::new(self.kind.clone())])
    }

    pub(crate) fn serve(&self) {
        let service = SandboxesService { store: self.hub.store.clone(), kinds: self.kinds() };
        tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    }

    pub(crate) async fn create(&self, profile: Option<ProfileId>) -> SandboxId {
        let kinds = self.kinds();
        self.hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new(profile))).await.unwrap()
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
        let waiting = async {
            let mut asked = Vec::new();
            while asked != expected {
                asked.extend(self.kind.asked());
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(Duration::from_secs(20), waiting).await.unwrap();
    }
}
