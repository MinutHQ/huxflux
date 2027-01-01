use std::{collections::BTreeMap, time::Duration};

use huxflux_agents::{
    AgentsListener, Choices, NamedBy, Naming, NewAgent, NewMessage, agent, create_agent, send_message,
    set_naming, waiting_messages,
};
use huxflux_kernel::{
    AgentId, CommandId, MachineId, ProjectId, RepositoryId, Result, Service, TaskId, WorkspaceId,
};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_projects::{
    NewLeader, NewProject, Project, ProjectLeader, ProjectsService, create_project, project, tools,
};
use huxflux_protocol::{
    CommandGate, GateResult, GatesDone, MERGE, Merge, MergeDone, Outcome, PREPARE_WORKSPACE,
    PrepareWorkspace, RUN_GATES, RunGates, START_TURN, StartTurn, TURN_ENDED, TurnEnded, TurnStarted,
    WorkspacePrepared,
};
use huxflux_store::Tx;
use huxflux_tasks::{Gate, NewTask, TaskState, TasksListener, check_task, create_task, task};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::role;
use huxflux_workspaces::add_repository;
use serde_json::Value;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

pub(crate) use Caller::User;

pub(crate) async fn hub() -> Hub {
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
        huxflux_artifacts::MIGRATIONS,
        huxflux_tasks::MIGRATIONS,
        huxflux_projects::MIGRATIONS,
    ];
    let hub = huxflux_testkit::hub_with_files(&migrations, |files| {
        TasksListener(AgentsListener::new(files.clone()))
    });
    // Looking for names would add requests that no test here is about.
    let off = Naming { by: NamedBy::Off, ..Naming::default() };
    run(&hub, move |tx| set_naming(tx, User, off)).await.unwrap();
    hub
}

/// Lets projects react to everything so far, as after a restart of the hub. No test has to wait for it.
pub(crate) async fn react(hub: &Hub) {
    let stopped = CancellationToken::new();
    stopped.cancel();
    Box::new(ProjectsService { store: hub.store.clone() }).run(stopped).await.unwrap();
}

/// The error code, if it failed.
pub(crate) async fn run<T: Send + 'static>(
    hub: &Hub,
    work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
) -> std::result::Result<T, &'static str> {
    hub.write(work).await.map_err(|error| error.code())
}

pub(crate) async fn load(hub: &Hub, id: ProjectId) -> Project {
    hub.read(move |connection| project(connection, id)).await
}

pub(crate) async fn caller(hub: &Hub, agent: AgentId) -> Caller {
    let project = hub.read(move |connection| role(connection, agent)).await.1;
    Caller::Agent(Subject { agent, project })
}

/// What the tool answers, or the error code, or the decision of the policy.
pub(crate) async fn call(hub: &Hub, agent: AgentId, name: &'static str, arguments: Value) -> String {
    let caller = caller(hub, agent).await;
    let call = move |tx: &mut Tx<'_>| {
        let tool = tools().into_iter().find(|tool| tool.definition().name == name).unwrap();
        tool.call(tx, caller, arguments)
    };
    match run(hub, call).await {
        Ok(Attempted::Done(text)) => text,
        Ok(Attempted::NotAllowed(decision)) => format!("{decision:?}"),
        Err(code) => code.into(),
    }
}

pub(crate) async fn repository(hub: &Hub) -> RepositoryId {
    let add = |tx: &mut Tx<'_>| add_repository(tx, User, "app", Some("https://example.com/app.git"));
    run(hub, add).await.unwrap()
}

/// An ordinary agent of the user.
pub(crate) async fn worker(hub: &Hub, machine: MachineId, repository: Option<RepositoryId>) -> AgentId {
    let new = NewAgent {
        account: None,
        name: Some("helper".into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository,
        base: None,
        project: None,
        direct: false,
        access: None,
        settings: BTreeMap::new(),
    };
    match run(hub, move |tx| create_agent(tx, User, new)).await.unwrap() {
        Attempted::Done(agent) => agent,
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

pub(crate) async fn say(hub: &Hub, from: Caller, to: AgentId, text: &str) {
    let new = NewMessage { text: text.into(), ..NewMessage::default() };
    run(hub, move |tx| send_message(tx, from, to, new)).await.unwrap();
}

pub(crate) fn new_project(leader: ProjectLeader, workers: Option<u32>) -> NewProject {
    NewProject {
        name: "Dark mode".into(),
        goal: "Everywhere".into(),
        link: None,
        leader,
        workers,
        tokens: None,
        preset: None,
        choices: Choices::default(),
        access: None,
        gates: vec![Gate::Command(CommandGate {
            name: "tests".into(),
            command: "make test".into(),
            seconds: 60,
        })],
    }
}

/// A project on one machine, which the test plays.
pub(crate) struct Team {
    pub(crate) hub: Hub,
    pub(crate) runner: Runner,
    pub(crate) machine: MachineId,
    pub(crate) id: ProjectId,
    pub(crate) leader: AgentId,
}

impl Team {
    /// The leader has heard its goal and has nothing to do.
    pub(crate) async fn new(workers: Option<u32>) -> Self {
        Self::with(|new| NewProject { workers, ..new }).await
    }

    pub(crate) async fn with(adjust: impl FnOnce(NewProject) -> NewProject) -> Self {
        let hub = hub().await;
        let (machine, repository) = (hub.pair().await, repository(&hub).await);
        let leader = NewLeader {
            account: None,
            harness: "claude".into(),
            machine,
            repository: Some(repository),
            base: None,
            settings: BTreeMap::new(),
        };
        let new = adjust(new_project(ProjectLeader::New(leader), Some(2)));
        let id = run(&hub, move |tx| create_project(tx, User, new)).await.unwrap();
        let leader = load(&hub, id).await.leader;
        let runner = hub.connect(machine).await;
        let mut team = Self { hub, runner, machine, id, leader };
        team.prepare().await;
        team.hear(leader).await;
        react(&team.hub).await;
        team
    }

    pub(crate) async fn load(&self) -> Project {
        load(&self.hub, self.id).await
    }

    pub(crate) async fn prepare(&mut self) {
        let (command, new) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        let folder = format!("/w/{}", new.workspace);
        self.runner.done(command, &WorkspacePrepared { folder }).await;
    }

    pub(crate) async fn start(&mut self, agent: AgentId) -> StartTurn {
        react(&self.hub).await;
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        assert_eq!(start.agent, agent, "{}", start.message.text);
        self.runner.done(command, &TurnStarted { session: Some("s".into()) }).await;
        start
    }

    pub(crate) async fn end(&mut self, start: &StartTurn, outcome: Outcome) {
        self.runner.say(TURN_ENDED, &TurnEnded { turn: start.turn, outcome }).await;
        react(&self.hub).await;
    }

    /// The message that the agent's next turn starts with. The turn ends at once.
    pub(crate) async fn hear(&mut self, agent: AgentId) -> String {
        let start = self.start(agent).await;
        self.end(&start, Outcome::Finished).await;
        start.message.text
    }

    /// Nobody has anything to do, now and after all reactions.
    pub(crate) async fn is_quiet(&mut self) -> bool {
        react(&self.hub).await;
        let leader = self.leader;
        let waiting = self.hub.read(move |connection| waiting_messages(connection, leader)).await;
        waiting.is_empty() && self.runner.pending().await.is_empty()
    }

    pub(crate) async fn call(&self, name: &'static str, arguments: Value) -> String {
        call(&self.hub, self.leader, name, arguments).await
    }

    pub(crate) async fn plan(&self, by: Caller, title: &str) -> TaskId {
        let new = NewTask { title: title.into(), project: Some(self.id), ..NewTask::default() };
        run(&self.hub, move |tx| create_task(tx, by, new)).await.unwrap()
    }

    pub(crate) async fn planned(&self, title: &str) -> TaskId {
        self.plan(caller(&self.hub, self.leader).await, title).await
    }

    /// A worker that has started on the task and works.
    pub(crate) async fn hire(&mut self, number: u32) -> (AgentId, StartTurn) {
        let answer = self.call("start_worker", serde_json::json!({ "task": number })).await;
        let agent: AgentId =
            answer.trim_start_matches("Started ").trim_end_matches('.').parse().expect(&answer);
        self.prepare().await;
        let start = self.start(agent).await;
        (agent, start)
    }

    /// The worker reports it finished, its turn ends, and every gate ends like this.
    pub(crate) async fn check(&mut self, id: TaskId, start: &StartTurn, revision: &str, passed: bool) {
        let (command, done) = self.gates(id, start, revision, passed).await;
        self.runner.done(command, &done).await;
        react(&self.hub).await;
    }

    /// The same, but the hub hasn't heard yet how the gates ended.
    pub(crate) async fn gates(
        &mut self,
        id: TaskId,
        start: &StartTurn,
        revision: &str,
        passed: bool,
    ) -> (CommandId, GatesDone) {
        let worker = caller(&self.hub, start.agent).await;
        run(&self.hub, move |tx| check_task(tx, worker, id)).await.unwrap();
        self.end(start, Outcome::Finished).await;
        let (command, gates) = self.runner.expect::<RunGates>(RUN_GATES).await;
        let result = |gate: &CommandGate| GateResult {
            name: gate.name.clone(),
            passed,
            exit: Some(i32::from(!passed)),
            timed_out: false,
            output: "the output".into(),
        };
        let results = gates.gates.iter().map(result).collect();
        (command, GatesDone { revision: Some(revision.into()), unfit: None, results })
    }

    /// Projects have reacted to all events when the gates end, and are about to tell the leaders.
    pub(crate) async fn end_gates_late(&mut self, command: CommandId, done: &GatesDone) {
        let (store, reacting) = (self.hub.store.clone(), self.hub.store.clone());
        let (started, is_held) = tokio::sync::oneshot::channel();
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        // Nothing is saved until the release. What is queued by then is saved in that order.
        let hold = tokio::spawn(async move {
            let hold = move |_: &mut Tx<'_>| {
                started.send(()).ok();
                wait.blocking_recv().ok();
                Ok(())
            };
            store.write(hold).await.unwrap();
        });
        is_held.await.unwrap();
        let reaction = tokio::spawn(async move {
            sleep(Duration::from_millis(100)).await;
            let stopped = CancellationToken::new();
            stopped.cancel();
            Box::new(ProjectsService { store: reacting }).run(stopped).await.unwrap();
        });
        let releasing = tokio::spawn(async move {
            sleep(Duration::from_millis(300)).await;
            release.send(()).ok();
        });
        self.runner.done(command, done).await;
        for task in [hold, reaction, releasing] {
            task.await.unwrap();
        }
    }

    /// A task that is done, with its merge on the way.
    pub(crate) async fn finished(&mut self, title: &str, revision: &str) -> (TaskId, AgentId) {
        let id = self.planned(title).await;
        let number = self.hub.read(move |connection| task(connection, id)).await.task.number;
        let (agent, start) = self.hire(number).await;
        self.check(id, &start, revision, true).await;
        (id, agent)
    }

    /// The next merge, which ends like this.
    pub(crate) async fn merge(&mut self, done: MergeDone) -> Merge {
        let (command, merge) = self.runner.expect::<Merge>(MERGE).await;
        self.runner.done(command, &done).await;
        react(&self.hub).await;
        merge
    }

    pub(crate) async fn state(&self, id: TaskId) -> TaskState {
        self.hub.read(move |connection| task(connection, id)).await.task.state
    }

    pub(crate) async fn workspace(&self, id: AgentId) -> WorkspaceId {
        self.hub.read(move |connection| agent(connection, id)).await.workspace
    }
}

pub(crate) fn merged() -> MergeDone {
    MergeDone::Merged { work: "w".into(), revision: "m".into() }
}

pub(crate) fn conflicts() -> MergeDone {
    MergeDone::Conflicts { paths: vec!["a.txt".into(), "b.txt".into()] }
}
