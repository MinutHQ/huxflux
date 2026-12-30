use std::collections::BTreeMap;

use huxflux_agents::{AgentsListener, NewAgent, create_agent};
use huxflux_artifacts::{ArtifactDetails, NewVersion, Published, ReceivedFile, artifact, publish_artifact};
use huxflux_files::{Who, save_file};
use huxflux_kernel::{AgentId, ArtifactId, FileHash, MachineId, ProjectId, Result};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_store::Tx;
use huxflux_testkit::Hub;

pub(crate) use Caller::User;

pub(crate) fn hub() -> Hub {
    let migrations = [
        huxflux_policy::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_sandboxes::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_web::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        huxflux_agents::MIGRATIONS,
        huxflux_artifacts::MIGRATIONS,
    ];
    huxflux_testkit::hub_with_files(&migrations, |files| AgentsListener::new(files.clone()))
}

/// The error code, if it failed.
pub(crate) async fn run<T: Send + 'static>(
    hub: &Hub,
    work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
) -> std::result::Result<T, &'static str> {
    hub.write(work).await.map_err(|error| error.code())
}

/// An agent on a machine of its own.
#[derive(Clone, Copy)]
pub(crate) struct Maker {
    pub(crate) agent: AgentId,
    pub(crate) machine: MachineId,
    pub(crate) project: Option<ProjectId>,
}

pub(crate) async fn maker(hub: &Hub) -> Maker {
    let machine = hub.pair().await;
    let new = NewAgent {
        name: Some("worker".into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        project: None,
        direct: false,
        access: None,
        settings: BTreeMap::new(),
    };
    match run(hub, move |tx| create_agent(tx, User, new)).await.unwrap() {
        Attempted::Done(agent) => Maker { agent, machine, project: None },
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

impl Maker {
    pub(crate) fn within(self, project: ProjectId) -> Self {
        Self { project: Some(project), ..self }
    }

    pub(crate) fn caller(self) -> Caller {
        Caller::Agent(Subject { agent: self.agent, project: self.project })
    }

    /// As if its machine had sent them.
    pub(crate) async fn send(self, hub: &Hub, files: &[(&str, &[u8])]) -> Vec<ReceivedFile> {
        let mut received = Vec::new();
        for (path, content) in files {
            let (store, content, from) = (hub.files.clone(), content.to_vec(), Who::Machine(self.machine));
            let save = move |tx: &mut Tx<'_>| {
                let hash = save_file(tx, &store, &content, from, "upload")?.hash;
                huxflux_files::stop_using(tx, "upload")?;
                Ok(hash)
            };
            received.push(ReceivedFile { path: (*path).into(), hash: run(hub, save).await.unwrap() });
        }
        received
    }

    pub(crate) async fn publish(
        self,
        hub: &Hub,
        new: NewVersion,
    ) -> std::result::Result<Published, &'static str> {
        run(hub, move |tx| publish_artifact(tx, self.caller(), &new)).await
    }

    pub(crate) async fn page(self, hub: &Hub, html: &str) -> Published {
        let files = self.send(hub, &[("index.html", html.as_bytes())]).await;
        self.publish(hub, NewVersion { files, ..titled("Sales") }).await.unwrap()
    }

    pub(crate) async fn next(
        self,
        hub: &Hub,
        id: ArtifactId,
        base: u32,
        html: &str,
    ) -> std::result::Result<Published, &'static str> {
        let files = self.send(hub, &[("index.html", html.as_bytes())]).await;
        self.publish(hub, NewVersion { artifact: Some(id), base: Some(base), files, ..NewVersion::default() })
            .await
    }
}

pub(crate) fn titled(title: &str) -> NewVersion {
    NewVersion { title: Some(title.into()), text: Some("What it shows".into()), ..NewVersion::default() }
}

pub(crate) async fn load(hub: &Hub, id: ArtifactId) -> ArtifactDetails {
    hub.read(move |connection| artifact(connection, User, id)).await
}

/// How often something needs this file.
pub(crate) async fn uses(hub: &Hub, hash: FileHash) -> u32 {
    let sql = "SELECT count(*) FROM files_uses WHERE hash = ?1";
    hub.read(move |connection| Ok(connection.query_row(sql, [hash.to_string()], |row| row.get(0))?)).await
}
