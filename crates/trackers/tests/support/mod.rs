mod host;
mod tracker;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub(crate) use Caller::User;
use host::Host;
use huxflux_agents::{AgentsListener, NewAgent, create_agent};
use huxflux_kernel::{AgentId, ApiKey, MachineId, Result, TaskId, TrackerId};
use huxflux_policy::{Attempted, Caller};
use huxflux_pulls::{PullAddress, link_pull};
use huxflux_store::{Clock, Tx};
use huxflux_tasks::{Assignee, TaskDetails, assign_task, comment_task, task, tasks};
use huxflux_testkit::{Hub, hub_with_clock};
use huxflux_trackers::{
    Connection, Filter, NewConnection, NewIssue, Queue, Sends, Step, Trackers, add_issue, connect_tracker,
    overview,
};
pub(crate) use tracker::{Fault, Handle, Own};

pub(crate) const MINUTE: Duration = Duration::from_mins(1);

/// A hub with an issue tracker, where time passes only when a test says so.
pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) clock: Clock,
    pub(crate) own: Arc<Own>,
    pub(crate) trackers: Trackers,
    pub(crate) queue: Queue,
    pub(crate) machine: MachineId,
    pub(crate) id: TrackerId,
}

pub(crate) fn key(text: &str) -> ApiKey {
    ApiKey::try_from(text.to_owned()).unwrap()
}

pub(crate) fn connection(filters: Vec<Filter>, sends: Sends) -> NewConnection {
    NewConnection {
        tracker: "own".into(),
        address: None,
        account: None,
        key: key("secret-key"),
        filters,
        sends,
        states: BTreeMap::new(),
    }
}

pub(crate) fn labelled(label: &str) -> Filter {
    Filter { label: Some(label.into()), ..Filter::default() }
}

pub(crate) fn named(issue: &str) -> NewIssue {
    NewIssue { issue: issue.into(), ..NewIssue::default() }
}

impl World {
    /// Three issues, of which none has a task.
    pub(crate) async fn new() -> Self {
        Self::with(Vec::new(), Sends::default()).await
    }

    pub(crate) async fn with(filters: Vec<Filter>, sends: Sends) -> Self {
        let clock = Clock::stopped_at("2026-01-01T00:00:00Z".parse().unwrap());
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
            huxflux_artifacts::MIGRATIONS,
            huxflux_tasks::MIGRATIONS,
            huxflux_trackers::MIGRATIONS,
        ];
        let hub = hub_with_clock(&migrations, |files| AgentsListener::new(files.clone()), clock.clone());
        let machine = hub.pair().await;
        let own = Arc::new(Own::default());
        (1..=3).for_each(|number| own.add(number));
        let trackers = Trackers::new(vec![Box::new(Handle(Arc::clone(&own)))]);
        let known = trackers.clone();
        let new = connection(filters, sends);
        let id = hub.write(move |tx| connect_tracker(tx, User, &known, new)).await.unwrap();
        let queue = Queue { store: hub.store.clone(), trackers: trackers.clone() };
        Self { hub, clock, own, trackers, queue, machine, id }
    }

    /// The error code, if it failed.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> std::result::Result<T, &'static str> {
        self.hub.write(work).await.map_err(|error| error.code())
    }

    pub(crate) async fn add(&self, new: NewIssue) -> std::result::Result<TaskId, &'static str> {
        let trackers = self.trackers.clone();
        self.run(move |tx| add_issue(tx, User, &trackers, &new)).await
    }

    /// A task for an issue that was read.
    pub(crate) async fn linked(&self, issue: &str) -> TaskId {
        let task = self.add(named(issue)).await.unwrap();
        self.settle().await;
        self.own.asked();
        task
    }

    pub(crate) async fn task(&self, id: TaskId) -> TaskDetails {
        self.hub.read(move |connection| task(connection, id)).await
    }

    pub(crate) async fn titles(&self) -> Vec<String> {
        let all = self.hub.read(|connection| tasks(connection, &huxflux_tasks::Filter::default())).await;
        let mut titles: Vec<_> = all.into_iter().map(|task| task.title).collect();
        titles.sort();
        titles
    }

    pub(crate) async fn start(&self, id: TaskId) -> AgentId {
        let new = NewAgent {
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
        let made = self.run(move |tx| create_agent(tx, User, new)).await.unwrap();
        let Attempted::Done(agent) = made else { panic!() };
        self.run(move |tx| assign_task(tx, User, id, Assignee::Agent { agent }, |_, _| Ok(())).map(drop))
            .await
            .unwrap();
        agent
    }

    pub(crate) async fn write(&self, id: TaskId, by: Caller, text: &'static str) {
        self.run(move |tx| comment_task(tx, by, id, text)).await.unwrap();
    }

    /// The comments of a task, such as `issue:Ann: Hello`.
    pub(crate) async fn comments(&self, id: TaskId) -> Vec<String> {
        let comments = self.task(id).await.comments;
        comments.into_iter().map(|comment| format!("{}: {}", comment.author, comment.text)).collect()
    }

    /// Gives an agent a pull request that was read.
    pub(crate) async fn publish(&self, agent: AgentId) {
        let address = PullAddress { host: "code.example.com".into(), repository: "me/app".into(), number: 7 };
        self.run(move |tx| link_pull(tx, User, agent, address)).await.unwrap();
        let queue = huxflux_pulls::Queue::new(self.hub.store.clone(), Arc::new(Host));
        while queue.step().await.unwrap() == huxflux_pulls::Step::Asked {}
    }

    pub(crate) async fn connection(&self) -> Connection {
        let trackers = self.trackers.clone();
        let all = self.hub.read(move |connection| overview(connection, &trackers)).await.connections;
        all.into_iter().find(|connection| connection.id == self.id).unwrap()
    }

    /// Does everything there is to do now, and says when to go on.
    pub(crate) async fn settle(&self) -> Option<i64> {
        for _ in 0..200 {
            if let Step::WaitUntil(until) = self.queue.step(self.id).await.unwrap() {
                return until;
            }
        }
        panic!("it never stops: {:?}", self.own.asked());
    }

    /// Lets time pass, and works whenever something is due.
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
}
