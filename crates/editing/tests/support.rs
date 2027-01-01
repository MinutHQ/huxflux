use std::{collections::BTreeMap, sync::Arc, time::Duration};

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_agents::{AgentsListener, NewAgent, create_agent};
use huxflux_artifacts::{
    ArtifactDetails, NewVersion, Published, ReceivedFile, Visitor, artifact, publish_artifact, text_of, tools,
};
use huxflux_editing::{Connection, Editing, News, Opened, Opening, Person, Seat};
use huxflux_files::{Who, save_file, stop_using};
use huxflux_kernel::{AgentId, ArtifactId, MachineId, Result};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_protocol::Event;
use huxflux_store::{Clock, Tx};
use huxflux_testkit::Hub;
use huxflux_tools::Tool;
use loro::{LoroDoc, LoroText, VersionVector};
use serde_json::json;
use tokio::sync::broadcast;

pub(crate) use Caller::User;

pub(crate) const PLAN: &str = "# Plan\n\nWe start on Monday.\n\nThe end.\n";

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
        huxflux_editing::MIGRATIONS,
    ];
    let clock = Clock::stopped_at("2027-01-01T10:00:00Z".parse().unwrap());
    huxflux_testkit::hub_with_clock(&migrations, |files| AgentsListener::new(files.clone()), clock)
}

/// A hub with an agent that made a document, and its editing as it runs in the hub.
pub(crate) struct Desk {
    pub(crate) hub: Hub,
    pub(crate) editing: Editing,
    pub(crate) agent: AgentId,
    pub(crate) machine: MachineId,
    pub(crate) plan: ArtifactId,
    events: broadcast::Receiver<Arc<Event>>,
}

impl Desk {
    pub(crate) async fn new() -> Self {
        Self::with(&[("plan.md", PLAN.as_bytes())]).await
    }

    pub(crate) async fn with(files: &[(&str, &[u8])]) -> Self {
        let hub = hub();
        let machine = hub.pair().await;
        let new = NewAgent {
            account: None,
            name: Some("writer".into()),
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
        let agent = match hub.write(move |tx| create_agent(tx, User, new)).await.unwrap() {
            Attempted::Done(agent) => agent,
            Attempted::NotAllowed(decision) => panic!("{decision:?}"),
        };
        let editing = Editing::new(hub.store.clone(), hub.files.clone());
        let events = hub.store.subscribe();
        let mut desk = Self { hub, editing, agent, machine, plan: ArtifactId::generate(), events };
        let new = NewVersion {
            files: desk.send(files).await,
            title: Some("Plan".into()),
            text: Some("What we do".into()),
            ..NewVersion::default()
        };
        desk.plan = desk.publish(new).await.unwrap().id;
        desk
    }

    pub(crate) fn caller(&self) -> Caller {
        Caller::Agent(Subject { agent: self.agent, project: None })
    }

    /// As if the agent's machine had sent them.
    pub(crate) async fn send(&self, files: &[(&str, &[u8])]) -> Vec<ReceivedFile> {
        let mut received = Vec::new();
        for (path, content) in files {
            let (store, content, from) =
                (self.hub.files.clone(), content.to_vec(), Who::Machine(self.machine));
            let save = move |tx: &mut Tx<'_>| {
                let hash = save_file(tx, &store, &content, from, "upload")?.hash;
                stop_using(tx, "upload")?;
                Ok(hash)
            };
            received.push(ReceivedFile { path: (*path).into(), hash: self.hub.write(save).await.unwrap() });
        }
        received
    }

    async fn publish(&self, new: NewVersion) -> Result<Published> {
        let caller = self.caller();
        self.hub.write(move |tx| publish_artifact(tx, caller, &new)).await
    }

    /// The agent uses its tool, and gets this answer.
    pub(crate) async fn agent_says(&mut self, base: u32, text: &str) -> std::result::Result<String, String> {
        self.agent_sends(base, &[("plan.md", text.as_bytes())]).await
    }

    pub(crate) async fn agent_sends(
        &mut self,
        base: u32,
        files: &[(&str, &[u8])],
    ) -> std::result::Result<String, String> {
        let files = self.send(files).await;
        let id = self.plan;
        let number =
            self.hub.read(move |connection| Ok(artifact(connection, User, id)?.artifact.number)).await;
        let arguments = json!({ "files": files, "artifact": number, "base": base });
        let (files, live, caller) = (self.hub.files.clone(), self.hub.live.clone(), self.caller());
        let publish = move |tx: &mut Tx<'_>| {
            let all: Vec<Box<dyn Tool>> = tools(&live, &files);
            all[0].call(tx, caller, arguments)
        };
        let answer = self.hub.write(publish).await.map_err(|error| error.code().to_owned())?;
        self.catch_up().await;
        match answer {
            Attempted::Done(text) => Ok(text),
            Attempted::NotAllowed(decision) => panic!("{decision:?}"),
        }
    }

    /// Handles everything that happened meanwhile.
    pub(crate) async fn catch_up(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.editing.hear(&event).await.unwrap();
        }
    }

    pub(crate) async fn later(&mut self, seconds: u64) {
        self.hub.store.clock.advance(Duration::from_secs(seconds));
        self.editing.tend().await.unwrap();
        self.catch_up().await;
    }

    /// Everybody loses the connection, and nothing that was in memory is left.
    pub(crate) fn restarts(&mut self) {
        self.editing = Editing::new(self.hub.store.clone(), self.hub.files.clone());
    }

    pub(crate) async fn details(&self) -> ArtifactDetails {
        let id = self.plan;
        self.hub.read(move |connection| artifact(connection, User, id)).await
    }

    pub(crate) async fn versions(&self) -> u32 {
        self.details().await.artifact.version
    }

    /// What is in a version of the artifact.
    pub(crate) async fn text(&self, version: u32) -> String {
        let (id, files) = (self.plan, self.hub.files.clone());
        let read = move |connection: &_| {
            text_of(&files, &huxflux_artifacts::manifest(connection, id, version)?.0, usize::MAX)
        };
        self.hub.read(read).await
    }

    pub(crate) async fn count(&self, table: &str) -> u32 {
        let sql = format!("SELECT count(*) FROM {table}");
        self.hub.read(move |connection| Ok(connection.query_row(&sql, [], |row| row.get(0))?)).await
    }

    pub(crate) async fn joins(&self, name: &str) -> Window {
        self.tries(name, Visitor::USER).await.unwrap()
    }

    pub(crate) async fn tries(
        &self,
        name: &str,
        visitor: Visitor,
    ) -> std::result::Result<Window, &'static str> {
        let person = Person { visitor, holder: name.into(), device: name.into() };
        let opening = self.editing.open(person.clone(), self.plan, Opening::default()).await;
        let (opened, connection) = opening.map_err(|error| error.code())?;
        let doc = LoroDoc::new();
        doc.import(&bytes(&opened.changes)).unwrap();
        doc.set_peer_id(opened.editor.parse().unwrap()).unwrap();
        let known = VersionVector::decode(&bytes(&opened.known)).unwrap();
        Ok(Window { person, opened, doc, known, connection: Some(connection) })
    }
}

pub(crate) fn bytes(base64: &str) -> Vec<u8> {
    BASE64_STANDARD.decode(base64).unwrap()
}

/// An editor in a window, without its screen.
pub(crate) struct Window {
    pub(crate) person: Person,
    pub(crate) opened: Opened,
    pub(crate) doc: LoroDoc,
    /// What the hub has.
    pub(crate) known: VersionVector,
    pub(crate) connection: Option<Connection>,
}

impl Window {
    pub(crate) fn text(&self) -> LoroText {
        self.doc.get_text("text")
    }

    pub(crate) fn shows(&self) -> String {
        self.text().to_string()
    }

    pub(crate) fn peer(&self) -> u64 {
        self.opened.editor.parse().unwrap()
    }

    pub(crate) fn seat(&self, desk: &Desk) -> Seat {
        Seat { artifact: desk.plan, document: self.opened.document, editor: self.peer() }
    }

    pub(crate) fn types(&self, at: usize, words: &str) {
        self.text().insert(at, words).unwrap();
        self.doc.commit();
    }

    pub(crate) fn unsent(&self) -> String {
        let all = self.doc.oplog_vv();
        let mut from = all.clone();
        from.insert(self.peer(), self.known.get(&self.peer()).copied().unwrap_or(0));
        serde_json::to_string(&self.doc.export_json_updates_without_peer_compression(&from, &all).unwrap())
            .unwrap()
    }

    pub(crate) async fn sends(&mut self, desk: &Desk) -> std::result::Result<(), &'static str> {
        let (seat, visitor, changes) = (self.seat(desk), &self.person.visitor, self.unsent());
        desk.editing
            .change(&self.person.holder, visitor, seat, changes)
            .await
            .map_err(|error| error.code())?;
        self.known = self.doc.oplog_vv();
        Ok(())
    }

    /// The next thing that it hears.
    pub(crate) async fn hears(&mut self) -> Option<News> {
        let next = self.connection.as_mut()?.next();
        let news = tokio::time::timeout(Duration::from_secs(5), next).await.unwrap();
        if let Some(News::Changed { changes }) = &news {
            self.doc.import(&bytes(changes)).unwrap();
        }
        news
    }

    /// Everything that is on its way already.
    pub(crate) async fn hears_all(&mut self) -> Vec<News> {
        let mut all = Vec::new();
        while let Some(connection) = &mut self.connection {
            let Ok(news) = tokio::time::timeout(Duration::ZERO, connection.next()).await else { break };
            let Some(news) = news else { break };
            if let News::Changed { changes } = &news {
                self.doc.import(&bytes(changes)).unwrap();
            }
            all.push(news);
        }
        all
    }

    pub(crate) fn loses_connection(&mut self) {
        self.connection = None;
    }

    /// Connects again with what it has. Returns whether it is still the same document.
    pub(crate) async fn comes_back(&mut self, desk: &Desk) -> bool {
        self.loses_connection();
        let opening = Opening {
            document: Some(self.opened.document),
            editor: Some(self.peer()),
            has: Some(self.doc.oplog_vv().encode()),
        };
        let (opened, connection) = desk.editing.open(self.person.clone(), desk.plan, opening).await.unwrap();
        let is_same = opened.document == self.opened.document;
        if !is_same {
            self.doc = LoroDoc::new();
        }
        self.doc.import(&bytes(&opened.changes)).unwrap();
        self.doc.set_peer_id(opened.editor.parse().unwrap()).unwrap();
        self.known = VersionVector::decode(&bytes(&opened.known)).unwrap();
        (self.opened, self.connection) = (opened, Some(connection));
        is_same
    }
}
