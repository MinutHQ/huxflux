mod host;
mod merging;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub(crate) use host::{Host, URL, author, comment, open};
use huxflux_agents::{AgentsListener, NewAgent, agent, create_agent, waiting_messages};
use huxflux_files::Files;
use huxflux_kernel::{AgentId, MachineId, PullId, WorkspaceId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, Published, START_TURN, StartTurn, TURN_ENDED, TurnEnded,
    TurnStarted, WORKSPACE_PUBLISHED, WorkspacePrepared, WorkspacePublished,
};
use huxflux_pulls::{CodeHosts, Pull, PullsListener, Queue, Step, pulls, pulls_of};
use huxflux_store::Clock;
use huxflux_testkit::{Hub, Runner, hub_with_clock};
pub(crate) use merging::blocker;

pub(crate) const MINUTE: Duration = Duration::from_mins(1);

/// A hub with one machine and a code host, where time passes only when a test says so.
pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) host: Arc<Host>,
    pub(crate) clock: Clock,
    pub(crate) queue: Queue,
    pub(crate) runner: Runner,
    pub(crate) machine: MachineId,
}

#[derive(Clone, Copy)]
pub(crate) struct Worker {
    pub(crate) agent: AgentId,
    pub(crate) workspace: WorkspaceId,
}

impl World {
    pub(crate) async fn new() -> Self {
        let clock = Clock::stopped_at("2026-01-01T00:00:00Z".parse().unwrap());
        let host = Arc::new(Host::new(clock.clone()));
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            huxflux_pulls::MIGRATIONS,
        ];
        let hosts = CodeHosts::new(vec![host.clone()]);
        let listener = |files: &Files| PullsListener { first: AgentsListener::new(files.clone()), hosts };
        let hub = hub_with_clock(&migrations, listener, clock.clone());
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        let queue = Queue::new(hub.store.clone(), host.clone());
        Self { hub, host, clock, queue, runner, machine }
    }

    pub(crate) fn hosts(&self) -> CodeHosts {
        CodeHosts::new(vec![self.host.clone()])
    }

    pub(crate) async fn worker(&mut self) -> Worker {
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

    /// The machine says that a commit was sent to a line of `me/app`.
    pub(crate) async fn publish(&mut self, worker: Worker, line: &str, commit: &str) {
        self.publish_to(worker, "me/app", Some(line), commit).await;
    }

    pub(crate) async fn publish_to(&mut self, worker: Worker, to: &str, line: Option<&str>, commit: &str) {
        self.publish_at(worker, &format!("{URL}/{to}.git"), line, commit).await;
    }

    pub(crate) async fn publish_at(&mut self, worker: Worker, at: &str, line: Option<&str>, commit: &str) {
        let one = Published { address: at.into(), line: line.map(Into::into), commits: vec![commit.into()] };
        let content =
            WorkspacePublished { workspace: worker.workspace, other_lines: Vec::new(), published: vec![one] };
        self.runner.say(WORKSPACE_PUBLISHED, &content).await;
    }

    /// Asks everything there is to ask now, and says when to continue.
    pub(crate) async fn settle(&self) -> Option<i64> {
        for _ in 0..200 {
            if let Step::WaitUntil(until) = self.queue.step().await.unwrap() {
                return until;
            }
        }
        panic!("it never stops asking: {:?}", self.host.requests());
    }

    /// Lets time pass, and asks whenever it is due.
    pub(crate) async fn pass(&self, time: Duration) {
        let end = self.now_ms() + i64::try_from(time.as_millis()).unwrap();
        while let Some(next) = self.settle().await.filter(|next| *next <= end) {
            assert!(next > self.now_ms());
            self.clock.advance(Duration::from_millis((next - self.now_ms()).try_into().unwrap()));
        }
        self.clock.advance(Duration::from_millis((end - self.now_ms()).try_into().unwrap()));
        self.settle().await;
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.clock.now().as_millisecond()
    }

    /// The repositories and numbers of an agent's pull requests, in order.
    pub(crate) async fn found(&self, worker: Worker) -> Vec<(String, u64)> {
        let pulls = self.hub.read(move |connection| pulls_of(connection, worker.agent)).await;
        let mut found: Vec<_> = pulls.into_iter().map(|pull| (pull.repository, pull.number)).collect();
        found.sort();
        found
    }

    pub(crate) async fn numbers(&self, worker: Worker) -> Vec<u64> {
        self.found(worker).await.into_iter().map(|(_, number)| number).collect()
    }

    pub(crate) async fn pull(&self, number: u64) -> Pull {
        let all = self.hub.read(pulls).await;
        all.into_iter().find(|pull| pull.number == number).unwrap()
    }

    pub(crate) async fn id(&self, number: u64) -> PullId {
        self.pull(number).await.id
    }

    /// The next message that the agent gets, after which its turn ends.
    pub(crate) async fn told(&mut self, worker: Worker) -> String {
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        assert_eq!(start.agent, worker.agent);
        self.runner.done(command, &TurnStarted { session: None }).await;
        self.runner.say(TURN_ENDED, &TurnEnded { turn: start.turn, outcome: Outcome::Finished }).await;
        start.message.text
    }

    pub(crate) async fn assert_not_told(&mut self) {
        assert_eq!(self.runner.pending().await, []);
    }

    pub(crate) async fn waiting(&self, worker: Worker) -> usize {
        self.hub.read(move |connection| waiting_messages(connection, worker.agent)).await.len()
    }
}
