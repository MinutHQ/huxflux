mod described;
mod host;

use std::{collections::BTreeMap, sync::Arc};

pub(crate) use Caller::User;
pub(crate) use described::check;
pub(crate) use host::Host;
use huxflux_agents::{AgentsListener, NewAgent, NewMessage, create_agent, send_message};
use huxflux_attention::{Kind, Need, needs};
use huxflux_kernel::{AgentId, MachineId, RequestId, Result, TurnId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_ASKED, TURN_ENDED, TurnAsked,
    TurnEnded, TurnStarted, WorkspacePrepared,
};
use huxflux_pulls::{CodeHosts, PullsListener};
use huxflux_store::Tx;
use huxflux_tasks::TasksListener;
use huxflux_testkit::{Hub, Runner, hub_with_files};
use serde_json::json;

/// One machine, and a code host that doesn't accept the sign-in.
pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) runner: Runner,
    pub(crate) machine: MachineId,
    pub(crate) hosts: CodeHosts,
}

impl World {
    pub(crate) async fn new() -> Self {
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_remote::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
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
        ];
        let hosts = CodeHosts::new(vec![Arc::new(Host)]);
        let heard = hosts.clone();
        let hub = hub_with_files(&migrations, |files| {
            TasksListener(PullsListener { first: AgentsListener::new(files.clone()), hosts: heard })
        });
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        Self { hub, runner, machine, hosts }
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> T {
        self.hub.write(work).await.unwrap()
    }

    /// A worker that is ready and has nothing to do.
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
        self.prepare().await;
        id
    }

    pub(crate) async fn prepare(&mut self) {
        let (command, _) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        self.runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    }

    pub(crate) async fn start(&mut self, agent: AgentId) -> TurnId {
        self.run(move |tx| send_message(tx, User, agent, said("go"))).await;
        self.started().await
    }

    pub(crate) async fn started(&mut self) -> TurnId {
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        self.runner.done(command, &TurnStarted { session: None }).await;
        start.turn
    }

    pub(crate) async fn end(&mut self, turn: TurnId, outcome: Outcome) {
        self.runner.say(TURN_ENDED, &TurnEnded { turn, outcome }).await;
    }

    pub(crate) async fn ask(&mut self, turn: TurnId, text: &str) -> RequestId {
        let question = RequestId::generate();
        let content = json!({ "kind": "form", "message": text });
        self.runner.say(TURN_ASKED, &TurnAsked { turn, question, content }).await;
        question
    }

    pub(crate) async fn needs(&self) -> Vec<Need> {
        let needs = self.hub.read(needs).await;
        check(&needs);
        needs
    }

    pub(crate) async fn listed(&self) -> Vec<(Kind, String, String)> {
        self.needs().await.into_iter().map(|need| (need.kind, need.title, need.text)).collect()
    }
}

pub(crate) fn one(kind: Kind, title: &str, text: &str) -> Vec<(Kind, String, String)> {
    vec![(kind, title.into(), text.into())]
}

pub(crate) fn said(text: &str) -> NewMessage {
    NewMessage { text: text.into(), ..NewMessage::default() }
}
