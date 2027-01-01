use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::Extension;
use huxflux_access::{Rights, connections};
use huxflux_agents::{AgentsListener, NewAgent, NewMessage, create_agent, send_message, transcript};
use huxflux_kernel::{AgentId, ConnectionId, EntryId, LinkId, MachineId};
use huxflux_links::{Links, routes};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_ENDED, TURN_ENTRY, TURN_SAVED,
    Tag, TurnEnded, TurnEntry, TurnSaved, TurnStarted, WorkspacePrepared,
};
use huxflux_store::Clock;
use huxflux_testkit::{Client, Hub, OtherSystem, Runner};
use huxflux_web::Web;
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub(crate) const REDIRECT: &str = "http://127.0.0.1:4242/links";

/// A hub and another system, both on this computer.
pub(crate) struct Pair {
    pub(crate) hub: Hub,
    pub(crate) links: Links,
    pub(crate) app: Client,
    pub(crate) other: OtherSystem,
    pub(crate) clock: Clock,
    /// Where the hub can be reached from outside.
    pub(crate) address: Arc<Mutex<Option<String>>>,
}

pub(crate) async fn pair() -> Pair {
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
        huxflux_links::MIGRATIONS,
    ];
    let clock = Clock::stopped_at("2026-03-02T08:00:00Z".parse().unwrap());
    let listener = |files: &huxflux_files::Files| AgentsListener::new(files.clone());
    let hub = huxflux_testkit::hub_with_clock(&migrations, listener, clock.clone());
    let other = OtherSystem::start(include_str!("../../client.json")).await;
    let address = Arc::new(Mutex::new(Some("https://hub.example".to_owned())));
    let (web, known) = (Web::new(hub.store.clone()), Arc::clone(&address));
    let reached = Arc::new(move |_: &_, _| Ok(known.lock().unwrap().clone()));
    let links = Links::new(web.clone(), hub.files.clone(), reached).unwrap();
    let links = links.with_client_page(other.client_page());
    let (api, _) = routes().split_for_parts();
    let api = api.layer(Extension(Caller::User)).layer(Extension(links.clone())).with_state(web);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = Client::new(&format!("http://{}", listener.local_addr().unwrap()), None);
    tokio::spawn(async move { axum::serve(listener, api).await });
    Pair { hub, links, app, other, clock, address }
}

pub(crate) fn rights(machines: BTreeSet<MachineId>) -> Rights {
    Rights {
        repositories: BTreeSet::new(),
        machines,
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 100,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    }
}

pub(crate) fn choice(code: &str) -> Value {
    json!({ "code": code, "rights": rights(BTreeSet::new()) })
}

impl Pair {
    /// Signs in there, which links nothing yet.
    pub(crate) async fn proposal(&self) -> Value {
        let new = json!({ "url": self.other.url, "redirect_uri": REDIRECT });
        let started = self.app.post("/v1/links/sign-in", &new).await;
        let back = self.other.sign_in(started["address"].as_str().unwrap()).await;
        self.app.post("/v1/links/sign-in/finish", &json!({ "address": back })).await
    }

    pub(crate) async fn agree(&self, codes: &[&str]) -> LinkId {
        let bots: Vec<_> = codes.iter().map(|code| choice(code)).collect();
        let new = json!({ "proposal": self.proposal().await["id"], "bots": bots });
        let made = self.app.post("/v1/links", &new).await;
        made["id"].as_str().unwrap().parse().unwrap()
    }

    /// Linked with "Helper", and both know everything.
    pub(crate) async fn linked(&self) -> (LinkId, ConnectionId) {
        let link = self.agree(&["helper"]).await;
        self.work().await;
        (link, self.bots().await.first().unwrap().0)
    }

    pub(crate) async fn work(&self) {
        self.links.work().await.unwrap();
    }

    /// The names of all outside agents that still have a key.
    pub(crate) async fn bots(&self) -> Vec<(ConnectionId, String)> {
        let all = self.hub.read(connections).await;
        all.into_iter().map(|one| (one.id, one.name)).collect()
    }

    pub(crate) async fn later(&self, by: Duration) {
        self.clock.advance(by);
        self.work().await;
    }

    /// An agent that has done one turn, and its machine.
    pub(crate) async fn worker(&self) -> (AgentId, Runner) {
        let machine = self.hub.pair().await;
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
        let made = self.hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
        let Attempted::Done(agent) = made else { panic!() };
        let mut runner = self.hub.connect(machine).await;
        let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
        self.say(agent, "first", vec![]).await;
        turn(&mut runner, "ready").await;
        (agent, runner)
    }

    pub(crate) async fn say(&self, agent: AgentId, text: &str, tags: Vec<Tag>) -> EntryId {
        let new = NewMessage { text: text.into(), tags, ..NewMessage::default() };
        self.hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap()
    }

    pub(crate) async fn said(&self, agent: AgentId) -> Vec<String> {
        let entries = self.hub.read(move |connection| transcript(connection, agent, None, 100)).await;
        entries.iter().rev().filter_map(|one| Some(one.content.get("text")?.as_str()?.to_owned())).collect()
    }
}

/// The agent says this in its next turn, which then ends. Returns what it was told.
pub(crate) async fn turn(runner: &mut Runner, text: &str) -> String {
    let (command, start) = runner.expect::<StartTurn>(START_TURN).await;
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    let content = json!({ "text": text });
    let entry = TurnEntry { turn: start.turn, id: EntryId::generate(), kind: "text".into(), content };
    runner.say(TURN_SAVED, &TurnSaved { turn: start.turn }).await;
    runner.say(TURN_ENTRY, &entry).await;
    let ended = TurnEnded { turn: start.turn, outcome: Outcome::Finished };
    runner.say(TURN_ENDED, &ended).await;
    start.message.text
}
