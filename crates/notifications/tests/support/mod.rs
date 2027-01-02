mod phone;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub(crate) use Caller::User;
use huxflux_access::add_client;
use huxflux_agents::{AgentsListener, NewAgent, NewMessage, agent, create_agent, send_message};
use huxflux_kernel::{AgentId, ClientId, DeviceId, MachineId, RequestId, Result, TurnId, WorkspaceId};
use huxflux_notifications::{Courier, Device, Lookers, NewDevice, Step, Ways, add_device, overview};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_ASKED, TURN_ENDED, TurnAsked,
    TurnEnded, TurnStarted, WorkspacePrepared,
};
use huxflux_store::{Clock, Tx};
use huxflux_testkit::{Hub, Runner, hub_with_clock};
use phone::ByPhone;
pub(crate) use phone::Phones;
use serde_json::json;

/// Longer than the hub waits for more.
pub(crate) const MOMENT: Duration = Duration::from_secs(5);

/// A hub with one machine, where time passes only when a test says so.
pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) clock: Clock,
    pub(crate) runner: Runner,
    machine: MachineId,
    pub(crate) phones: Arc<Phones>,
    pub(crate) ways: Ways,
    pub(crate) lookers: Lookers,
    pub(crate) courier: Courier,
}

impl World {
    pub(crate) async fn new() -> Self {
        let clock = Clock::stopped_at("2026-01-01T12:00:00Z".parse().unwrap());
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_remote::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_crashes::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_files::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_plugins::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            huxflux_pulls::MIGRATIONS,
            huxflux_artifacts::MIGRATIONS,
            huxflux_tasks::MIGRATIONS,
            huxflux_projects::MIGRATIONS,
            huxflux_attention::MIGRATIONS,
            huxflux_notifications::MIGRATIONS,
        ];
        let hub = hub_with_clock(&migrations, |files| AgentsListener::new(files.clone()), clock.clone());
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        let phones = Arc::new(Phones::default());
        let ways = Ways::new(vec![Box::new(ByPhone(Arc::clone(&phones)))]);
        let lookers = Lookers::new(Duration::ZERO);
        let courier = Courier::start(hub.store.clone(), ways.clone(), lookers.clone()).await.unwrap();
        Self { hub, clock, runner, machine, phones, ways, lookers, courier }
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> T {
        self.hub.write(work).await.unwrap()
    }

    pub(crate) async fn client(&self) -> ClientId {
        self.run(|tx| add_client(tx, User, "app")).await.0
    }

    /// A phone at this address, with its own app.
    pub(crate) async fn phone(&self, name: &str) -> DeviceId {
        let client = self.client().await;
        self.add(client, name).await
    }

    pub(crate) async fn add(&self, client: ClientId, name: &str) -> DeviceId {
        let (ways, new) = (self.ways.clone(), at(name));
        self.settle().await;
        self.run(move |tx| add_device(tx, User, &ways, client, new)).await.0
    }

    pub(crate) async fn devices(&self) -> Vec<Device> {
        let ways = self.ways.clone();
        self.hub.read(move |connection| overview(connection, &ways)).await.devices
    }

    /// Sends everything that is due now, and says when to continue.
    pub(crate) async fn settle(&self) -> Option<i64> {
        for _ in 0..50 {
            if let Step::WaitUntil(until) = self.courier.step().await.unwrap() {
                return until;
            }
        }
        panic!("it never stops")
    }

    pub(crate) async fn pass(&self, time: Duration) {
        self.settle().await;
        self.clock.advance(time);
        self.settle().await;
    }

    pub(crate) async fn worker(&mut self, name: &str) -> AgentId {
        let new = NewAgent {
            account: None,
            name: Some(name.into()),
            message: None,
            harness: "claude".into(),
            machine: self.machine,
            repository: None,
            base: None,
            direct: false,
            project: None,
            access: None,
            settings: BTreeMap::new(),
        };
        let Attempted::Done(id) = self.run(|tx| create_agent(tx, User, new)).await else { panic!() };
        let (command, _) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        self.runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
        id
    }

    pub(crate) async fn start(&mut self, agent: AgentId) -> TurnId {
        let message = NewMessage { text: "go".into(), ..NewMessage::default() };
        self.run(move |tx| send_message(tx, User, agent, message)).await;
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        self.runner.done(command, &TurnStarted { session: None }).await;
        start.turn
    }

    pub(crate) async fn finish(&mut self, turn: TurnId) {
        self.runner.say(TURN_ENDED, &TurnEnded { turn, outcome: Outcome::Finished }).await;
    }

    /// Starts a turn in which the agent asks this.
    pub(crate) async fn asks(&mut self, agent: AgentId, text: &str) -> RequestId {
        let turn = self.start(agent).await;
        self.ask(turn, text).await
    }

    pub(crate) async fn ask(&mut self, turn: TurnId, text: &str) -> RequestId {
        let question = RequestId::generate();
        let content = json!({ "kind": "form", "message": text });
        self.runner.say(TURN_ASKED, &TurnAsked { turn, question, content }).await;
        question
    }

    pub(crate) async fn answer(&self, question: RequestId) {
        self.run(move |tx| huxflux_agents::answer_question(tx, User, question, json!({ "content": null })))
            .await;
    }

    pub(crate) async fn workspace(&self, id: AgentId) -> WorkspaceId {
        self.hub.read(move |connection| agent(connection, id)).await.workspace
    }
}

pub(crate) fn at(name: &str) -> NewDevice {
    let address = json!({ "number": name });
    NewDevice { name: name.into(), way: "phone".into(), address, can_take_back: true }
}
