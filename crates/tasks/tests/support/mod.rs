use std::collections::{BTreeMap, BTreeSet};

use huxflux_agents::{AgentsListener, agent};
use huxflux_kernel::{AgentId, CommandId, MachineId, ProjectId, RepositoryId, Result, TaskId};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_protocol::{
    CommandGate, GateResult, GatesDone, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, RUN_GATES, RunGates,
    START_TURN, StartTurn, TURN_ENDED, TurnEnded, TurnStarted, Unfit, WorkspacePrepared,
};
use huxflux_store::Tx;
use huxflux_tasks::{
    Assignee, Filter, Gate, NewTask, NewWorker, Task, TaskDetails, TaskState, TasksListener, assign_task,
    check_task, create_task, task, tasks,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};
use huxflux_workspaces::add_repository;

pub(crate) use Caller::User;

pub(crate) fn hub() -> Hub {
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
    ];
    huxflux_testkit::hub_with_files(&migrations, |files| TasksListener(AgentsListener::new(files.clone())))
}

pub(crate) fn as_agent(agent: AgentId) -> Caller {
    Caller::Agent(Subject { agent, project: None })
}

pub(crate) fn within(agent: AgentId, project: ProjectId) -> Caller {
    Caller::Agent(Subject { agent, project: Some(project) })
}

pub(crate) fn titled(title: &str) -> NewTask {
    NewTask { title: title.into(), ..NewTask::default() }
}

pub(crate) fn after(title: &str, needs: &[TaskId]) -> NewTask {
    NewTask { depends_on: needs.iter().copied().collect::<BTreeSet<_>>(), ..titled(title) }
}

pub(crate) fn command(name: &str) -> Gate {
    Gate::Command(CommandGate { name: name.into(), command: format!("make {name}"), seconds: 60 })
}

/// The error code, if it failed.
pub(crate) async fn run<T: Send + 'static>(
    hub: &Hub,
    work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
) -> std::result::Result<T, &'static str> {
    hub.write(work).await.map_err(|error| error.code())
}

pub(crate) async fn create(hub: &Hub, new: NewTask) -> TaskId {
    run(hub, move |tx| create_task(tx, User, new)).await.unwrap()
}

pub(crate) async fn load(hub: &Hub, id: TaskId) -> TaskDetails {
    hub.read(move |connection| task(connection, id)).await
}

pub(crate) async fn state(hub: &Hub, id: TaskId) -> TaskState {
    load(hub, id).await.task.state
}

pub(crate) async fn board(hub: &Hub) -> Vec<Task> {
    hub.read(|connection| tasks(connection, &Filter::default())).await
}

pub(crate) async fn titles(hub: &Hub) -> Vec<String> {
    board(hub).await.into_iter().map(|task| task.title).collect()
}

pub(crate) async fn repository(hub: &Hub) -> RepositoryId {
    let name = RepositoryId::generate().to_string();
    let add = move |tx: &mut Tx<'_>| {
        add_repository(tx, User, &name, Some(&format!("https://example.com/{name}.git")))
    };
    run(hub, add).await.unwrap()
}

pub(crate) async fn give(
    hub: &Hub,
    caller: Caller,
    id: TaskId,
    to: Assignee,
) -> std::result::Result<AgentId, &'static str> {
    match run(hub, move |tx| assign_task(tx, caller, id, to, |_, _| Ok(()))).await? {
        Attempted::Done(worker) => Ok(worker),
        Attempted::NotAllowed(_) => Err("not_allowed"),
    }
}

pub(crate) async fn join(hub: &Hub, agent: AgentId, role: Role, project: ProjectId) -> Caller {
    run(hub, move |tx| set_role(tx, agent, role, Some(project))).await.unwrap();
    within(agent, project)
}

pub(crate) fn new_worker(machine: MachineId) -> Assignee {
    Assignee::New(NewWorker {
        account: None,
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        settings: BTreeMap::new(),
        access: None,
    })
}

/// A worker on its own machine, which the test plays.
pub(crate) struct Player {
    pub(crate) agent: AgentId,
    pub(crate) runner: Runner,
}

impl Player {
    /// Starts a new worker on the task. It is ready, and has the task as its first message.
    pub(crate) async fn on(hub: &Hub, id: TaskId) -> Self {
        let mut player = Self::hired(hub, id).await;
        player.hear().await;
        player
    }

    /// A new worker, before its first message.
    pub(crate) async fn hired(hub: &Hub, id: TaskId) -> Self {
        let machine = hub.pair().await;
        let agent = give(hub, User, id, new_worker(machine)).await.unwrap();
        let mut runner = hub.connect(machine).await;
        let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
        Self { agent, runner }
    }

    /// The text that the agent's next turn starts with. The turn ends at once.
    pub(crate) async fn hear(&mut self) -> String {
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        self.runner.done(command, &TurnStarted { session: Some("s".into()) }).await;
        self.runner.say(TURN_ENDED, &TurnEnded { turn: start.turn, outcome: Outcome::Finished }).await;
        start.message.text
    }

    pub(crate) async fn is_left_alone(&mut self) -> bool {
        self.runner.pending().await.is_empty()
    }

    /// The gates that its machine has to run.
    pub(crate) async fn finish(&mut self, hub: &Hub, id: TaskId) -> (CommandId, RunGates) {
        let caller = as_agent(self.agent);
        run(hub, move |tx| check_task(tx, caller, id)).await.unwrap();
        self.runner.expect::<RunGates>(RUN_GATES).await
    }

    /// Reports the task finished, and plays the machine on which every gate ends like this.
    pub(crate) async fn check(&mut self, hub: &Hub, id: TaskId, revision: &str, exit: i32) {
        let (command, run) = self.finish(hub, id).await;
        self.runner.done(command, &gates_done(&run, revision, exit)).await;
    }
}

pub(crate) fn gates_done(run: &RunGates, revision: &str, exit: i32) -> GatesDone {
    let result = |gate: &CommandGate| GateResult {
        name: gate.name.clone(),
        passed: exit == 0,
        exit: Some(exit),
        timed_out: false,
        output: "the output".into(),
    };
    let results = run.gates.iter().map(result).collect();
    GatesDone { revision: Some(revision.into()), unfit: None, results }
}

pub(crate) fn unfit(unfit: Unfit, done: GatesDone) -> GatesDone {
    GatesDone { unfit: Some(unfit), ..done }
}

pub(crate) async fn workspace_of(hub: &Hub, id: AgentId) -> huxflux_kernel::WorkspaceId {
    hub.read(move |connection| agent(connection, id)).await.workspace
}
