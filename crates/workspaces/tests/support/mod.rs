use huxflux_kernel::{AgentId, MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_machines::Listener;
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, RunnerEvent, WorkspacePrepared};
use huxflux_store::Tx;
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{
    NewWorkspace, Rescue, Workspace, add_repository, create_workspace, react, workspace,
};

struct Reactions;

impl Listener for Reactions {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        react(tx, machine, event).map(drop)
    }
}

pub(crate) fn hub() -> Hub {
    let migrations = [
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_policy::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
    ];
    huxflux_testkit::hub(&migrations, Reactions)
}

pub(crate) const URL: &str = "https://example.com/app.git";

pub(crate) async fn repository(hub: &Hub) -> RepositoryId {
    hub.write(|tx| add_repository(tx, Caller::User, "app", Some(URL))).await.unwrap()
}

pub(crate) fn on_line(repository: RepositoryId, line: &str) -> NewWorkspace {
    NewWorkspace {
        repository: Some(repository),
        line: Some(line.into()),
        base: Some("main".into()),
        project: None,
        direct: false,
        copy: None,
    }
}

pub(crate) async fn create(hub: &Hub, machine: MachineId, new: NewWorkspace) -> Result<WorkspaceId> {
    hub.write(move |tx| create_workspace(tx, machine, new)).await
}

pub(crate) async fn load(hub: &Hub, id: WorkspaceId) -> Workspace {
    hub.read(move |connection| workspace(connection, id)).await.unwrap()
}

pub(crate) fn an_agent() -> Caller {
    Caller::Agent(Subject { agent: AgentId::generate(), project: None })
}

/// A machine with one workspace that is ready.
pub(crate) struct Place {
    pub(crate) hub: Hub,
    pub(crate) machine: MachineId,
    pub(crate) runner: Runner,
    pub(crate) workspace: WorkspaceId,
}

impl Place {
    pub(crate) fn rescue(&self) -> Rescue {
        Rescue { store: self.hub.store.clone(), live: self.hub.live.clone(), max_bytes: 100 }
    }
}

pub(crate) async fn ready_place() -> Place {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let mut runner = hub.connect(machine).await;
    let workspace = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    Place { hub, machine, runner, workspace }
}
