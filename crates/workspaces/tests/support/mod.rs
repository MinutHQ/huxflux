use huxflux_kernel::{AgentId, MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_machines::Listener;
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::RunnerEvent;
use huxflux_store::Tx;
use huxflux_testkit::Hub;
use huxflux_workspaces::{NewWorkspace, Workspace, add_repository, create_workspace, react, workspace};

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
