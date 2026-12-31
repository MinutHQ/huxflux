mod earlier;

use std::{sync::Arc, time::Duration};

pub(crate) use earlier::{AT, Earlier, migrations};
use huxflux_agents::{Agent, AgentsListener, agents, transcript};
use huxflux_github::{Github, Program};
use huxflux_importer::{
    Copies, Import, ImportState, ImporterService, NewImport, Ports, Preview, import, preview, start_import,
};
use huxflux_kernel::{AgentId, MachineId, Result, Supervisor};
use huxflux_policy::Caller;
use huxflux_pulls::CodeHosts;
use huxflux_store::Clock;
use huxflux_testkit::{Hub, hub_with_files};
use serde_json::Value;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) machine: MachineId,
    pub(crate) hosts: CodeHosts,
    pub(crate) copies: Copies,
    _copies: TempDir,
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
            huxflux_importer::MIGRATIONS,
        ];
        let hub = hub_with_files(&migrations, |files| AgentsListener::new(files.clone()));
        let machine = hub.pair().await;
        let domain = "github.com";
        let host = Github::new(domain, Arc::new(Program::new(domain)), Clock::default());
        let folder = TempDir::new().unwrap();
        // The usual ports could belong to a real one on this computer.
        let copies = Copies { folder: folder.path().join("copies"), ports: Ports(vec![]) };
        Self { hub, machine, hosts: CodeHosts::new(vec![Arc::new(host)]), copies, _copies: folder }
    }

    pub(crate) fn from(&self, earlier: &Earlier) -> NewImport {
        NewImport { folder: earlier.data().to_str().unwrap().into(), machine: self.machine }
    }

    pub(crate) async fn preview(&self, earlier: &Earlier) -> Result<Preview, &'static str> {
        let preview = preview(&self.hub.store, &self.hosts, &self.copies, &self.from(earlier)).await;
        preview.map_err(|error| error.code())
    }

    pub(crate) async fn start(&self, earlier: &Earlier) {
        let new = self.from(earlier);
        self.hub.write(move |tx| start_import(tx, Caller::User, &new)).await.unwrap();
    }

    /// Runs the service until it is told to stop.
    pub(crate) fn serve(&self) -> (CancellationToken, tokio::task::JoinHandle<()>) {
        let service = ImporterService {
            store: self.hub.store.clone(),
            hosts: self.hosts.clone(),
            copies: self.copies.clone(),
        };
        let stop = CancellationToken::new();
        let stopped = stop.clone().cancelled_owned();
        let running = Supervisor::new(Duration::from_secs(5)).with(service).run(stopped);
        (stop, tokio::spawn(async { running.await.unwrap() }))
    }

    pub(crate) async fn import(&self, earlier: &Earlier) -> Import {
        self.start(earlier).await;
        self.finish().await
    }

    /// Runs until the import has ended.
    pub(crate) async fn finish(&self) -> Import {
        let mut events = self.hub.store.subscribe();
        let (stop, ended) = self.serve();
        let last = loop {
            let last = self.last().await;
            if last.state != ImportState::Running {
                break last;
            }
            _ = events.recv().await;
        };
        stop.cancel();
        ended.await.unwrap();
        last
    }

    pub(crate) async fn last(&self) -> Import {
        self.hub.read(import).await.unwrap()
    }

    pub(crate) async fn agents(&self) -> Vec<Agent> {
        let mut agents = self.hub.read(agents).await;
        agents.sort_by_key(|agent| agent.id);
        agents
    }

    pub(crate) async fn agent(&self, name: &str) -> Agent {
        self.agents().await.into_iter().find(|agent| agent.name == name).unwrap()
    }

    /// Kind and content, oldest first.
    pub(crate) async fn said(&self, agent: AgentId) -> Vec<(String, Value)> {
        let entries = self.hub.read(move |connection| transcript(connection, agent, None, 200)).await;
        entries.into_iter().rev().map(|entry| (entry.kind, entry.content)).collect()
    }
}
