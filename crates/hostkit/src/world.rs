use std::{collections::BTreeMap, sync::Arc, time::Duration};

use huxflux_agents::{AgentsListener, NewAgent, agent, create_agent};
use huxflux_files::Files;
use huxflux_kernel::{AgentId, MachineId, WorkspaceId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, Published, START_TURN, StartTurn, TURN_ENDED, TurnEnded,
    TurnStarted, WORKSPACE_PUBLISHED, WorkspacePrepared, WorkspacePublished,
};
use huxflux_pulls::{CodeHost, CodeHosts, PullsListener, Queue, Step, pulls_of};
use huxflux_store::Clock;
use huxflux_testkit::{Hub, Runner, hub_with_clock};

pub const MINUTE: Duration = Duration::from_mins(1);

/// A hub with one machine that asks a code host. Time passes only when the test says so.
pub struct World {
    pub hub: Hub,
    clock: Clock,
    address: String,
    queue: Queue,
    runner: Runner,
    machine: MachineId,
}

#[derive(Clone, Copy)]
pub struct Worker {
    pub agent: AgentId,
    workspace: WorkspaceId,
}

impl World {
    /// Work is published to `address`, which ends where the repository begins.
    pub async fn new(host: Arc<dyn CodeHost>, address: &str, clock: Clock) -> Self {
        let hosts = CodeHosts::new(vec![host.clone()]);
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
            huxflux_pulls::MIGRATIONS,
        ];
        let listener = |files: &Files| PullsListener { first: AgentsListener::new(files.clone()), hosts };
        let hub = hub_with_clock(&migrations, listener, clock.clone());
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        let queue = Queue::new(hub.store.clone(), host);
        Self { hub, clock, address: address.into(), queue, runner, machine }
    }

    pub async fn worker(&mut self) -> Worker {
        let new = NewAgent {
            account: None,
            name: Some("worker".into()),
            message: None,
            harness: "claude".into(),
            machine: self.machine,
            repository: None,
            base: None,
            project: None,
            direct: false,
            access: None,
            settings: BTreeMap::new(),
        };
        let made = self.hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
        let Attempted::Done(id) = made else { panic!("{made:?}") };
        let (command, _) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        self.runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
        let workspace = self.hub.read(move |connection| agent(connection, id)).await.workspace;
        Worker { agent: id, workspace }
    }

    pub async fn publish(&mut self, worker: Worker, repository: &str, line: &str, commit: &str) {
        let one = Published {
            address: format!("{}{repository}", self.address),
            line: Some(line.into()),
            commits: vec![commit.into()],
        };
        let content =
            WorkspacePublished { workspace: worker.workspace, other_lines: Vec::new(), published: vec![one] };
        self.runner.say(WORKSPACE_PUBLISHED, &content).await;
    }

    /// Lets time pass, and asks whenever it is due.
    pub async fn pass(&self, time: Duration) {
        let end = self.now_ms() + i64::try_from(time.as_millis()).unwrap();
        loop {
            match self.queue.step().await.unwrap() {
                Step::Asked => {}
                Step::WaitUntil(Some(next)) if next <= end => self.advance_to(next),
                Step::WaitUntil(_) => return self.advance_to(end),
            }
        }
    }

    fn advance_to(&self, at_ms: i64) {
        self.clock.advance(Duration::from_millis((at_ms - self.now_ms()).try_into().unwrap()));
    }

    pub fn now_ms(&self) -> i64 {
        self.clock.now().as_millisecond()
    }

    pub async fn numbers(&self, worker: Worker) -> Vec<u64> {
        let pulls = self.hub.read(move |connection| pulls_of(connection, worker.agent)).await;
        pulls.into_iter().map(|pull| pull.number).collect()
    }

    /// Every message that agents got since the last call. Their turns end at once.
    pub async fn told(&mut self) -> Vec<(AgentId, String)> {
        let mut told = Vec::new();
        loop {
            let commands = self.runner.pending().await;
            if commands.is_empty() {
                return told;
            }
            for command in commands {
                assert_eq!(command.kind, START_TURN);
                let start: StartTurn = serde_json::from_value(command.data).unwrap();
                self.runner.done(command.id, &TurnStarted { session: None }).await;
                let ended = TurnEnded { turn: start.turn, outcome: Outcome::Finished };
                self.runner.say(TURN_ENDED, &ended).await;
                told.push((start.agent, start.message.text));
            }
        }
    }
}
