pub(crate) mod hooks;
pub(crate) mod official;
pub(crate) mod receiver;
pub(crate) mod stream;

use std::{collections::BTreeSet, sync::atomic::AtomicU32};

pub(crate) use Caller::User;
use huxflux_access::{
    NewBot, Person, Rights, Writers, add_bot, add_connection, add_link, change_connection, remove_connection,
};
use huxflux_agents::{AgentsListener, NamedBy, Naming, set_naming};
use huxflux_connections::{
    CallbacksService, ConnectionsService, Kind, NewRequest, Outbound, Progress, State, Voice, ask, progress,
    refresh, routes,
};
use huxflux_kernel::{ConnectionId, MachineId, OutsideRequestId, RequestId, Result, Service, TurnId};
use huxflux_policy::Caller;
use huxflux_profiles::Access;
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_ASKED, TURN_ENDED, TURN_ENTRY,
    TurnAsked, TurnEnded, TurnEntry, TurnStarted, WorkspacePrepared,
};
use huxflux_store::{Clock, Replay, Tx};
use huxflux_tasks::TasksListener;
use huxflux_testkit::{Client, Hub, Runner, hub_with_clock};
use huxflux_web::Web;
use jiff::Timestamp;
pub(crate) use receiver::Receiver;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub(crate) const VERSION: &str = "2026-07-28";

/// One machine, and one outside agent that may use it.
pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) runner: Runner,
    pub(crate) machine: MachineId,
    pub(crate) me: ConnectionId,
    pub(crate) key: String,
    /// How the hub calls addresses.
    pub(crate) outbound: Outbound,
}

pub(crate) fn rights(machine: MachineId) -> Rights {
    Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 3,
        tokens: 100,
        projects: true,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    }
}

pub(crate) fn work(text: &str) -> NewRequest {
    NewRequest { text: text.into(), title: Some("helper".into()), ..NewRequest::default() }
}

impl World {
    pub(crate) async fn new() -> Self {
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
            huxflux_projects::MIGRATIONS,
            huxflux_connections::MIGRATIONS,
            huxflux_remote::MIGRATIONS,
        ];
        let hub = hub_with_clock(
            &migrations,
            |files| TasksListener(AgentsListener::new(files.clone())),
            Clock::stopped_at(Timestamp::now()),
        );
        // Looking for names would add commands that no test here is about.
        let off = Naming { by: NamedBy::Off, ..Naming::default() };
        hub.write(move |tx| set_naming(tx, User, off)).await.unwrap();
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        let (me, key) = connect(&hub, rights(machine)).await;
        Self { hub, runner, machine, me, key, outbound: Outbound::new().unwrap() }
    }

    /// The error code, if it failed.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T, &'static str> {
        self.hub.write(work).await.map_err(|error| error.code())
    }

    pub(crate) async fn allow(&self, rights: Rights) {
        let me = self.me;
        self.run(move |tx| change_connection(tx, User, me, "planner", rights)).await.unwrap();
    }

    pub(crate) async fn take_back(&self) {
        let me = self.me;
        self.run(move |tx| remove_connection(tx, User, me)).await.unwrap();
    }

    pub(crate) async fn ask(&self, new: NewRequest) -> Result<OutsideRequestId, &'static str> {
        let me = self.me;
        self.run(move |tx| ask(tx, me, &new, None)).await
    }

    pub(crate) async fn load(&self, id: OutsideRequestId) -> Progress {
        let me = self.me;
        self.hub.read(move |connection| progress(connection, me, id)).await
    }

    pub(crate) async fn state(&self, id: OutsideRequestId) -> State {
        self.load(id).await.state
    }

    pub(crate) async fn prepare(&mut self) {
        let (command, _) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        self.runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    }

    pub(crate) async fn started(&mut self) -> StartTurn {
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        self.runner.done(command, &TurnStarted { session: None }).await;
        start
    }

    /// A worker that works on this.
    pub(crate) async fn working(&mut self, text: &str) -> (OutsideRequestId, TurnId) {
        let id = self.ask(work(text)).await.unwrap();
        self.prepare().await;
        (id, self.started().await.turn)
    }

    pub(crate) async fn reply(&mut self, turn: TurnId, text: &str) {
        let content = json!({ "text": text });
        let entry = TurnEntry { turn, id: huxflux_kernel::EntryId::generate(), kind: "text".into(), content };
        self.runner.say(TURN_ENTRY, &entry).await;
    }

    pub(crate) async fn end(&mut self, turn: TurnId, outcome: Outcome) {
        self.runner.say(TURN_ENDED, &TurnEnded { turn, outcome }).await;
    }

    pub(crate) async fn finish(&mut self, turn: TurnId, text: &str) {
        self.reply(turn, text).await;
        self.end(turn, Outcome::Finished).await;
    }

    pub(crate) async fn asks(&mut self, turn: TurnId, content: Value) -> RequestId {
        let question = RequestId::generate();
        self.runner.say(TURN_ASKED, &TurnAsked { turn, question, content }).await;
        question
    }

    pub(crate) async fn refresh(&self) {
        self.run(refresh).await.unwrap();
    }

    /// Looks at everything so far, as after a restart of the hub.
    pub(crate) async fn catch_up(&self) {
        let stopped = CancellationToken::new();
        stopped.cancel();
        Box::new(ConnectionsService { store: self.hub.store.clone() }).run(stopped).await.unwrap();
    }

    /// Kept up to date from here on, as in a hub that runs.
    pub(crate) fn follow_along(&self) {
        let service = Box::new(ConnectionsService { store: self.hub.store.clone() });
        tokio::spawn(service.run(CancellationToken::new()));
        tokio::spawn(Box::new(self.service()).run(CancellationToken::new()));
    }

    /// Calls every address that is due.
    pub(crate) async fn call(&self) {
        self.service().step().await.unwrap();
    }

    pub(crate) fn service(&self) -> CallbacksService {
        CallbacksService::new(self.hub.store.clone(), self.hub.files.clone(), self.outbound.clone())
    }

    /// How many addresses are known.
    pub(crate) async fn callbacks(&self) -> i64 {
        let sql = "SELECT count(*) FROM connections_callbacks";
        self.hub.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get(0))?)).await
    }

    /// The news about this connection, without its own changes.
    pub(crate) async fn news(&self) -> Vec<String> {
        self.told().await.into_iter().map(|(name, _)| name).collect()
    }

    /// Everything that the outside agent was told, by name.
    pub(crate) async fn told(&self) -> Vec<(String, Value)> {
        let Replay::Events(events) = self.hub.store.events_after(0, 10_000).await.unwrap() else { panic!() };
        let topic = format!("connection:{}", self.me);
        let mine = events.into_iter().filter(|event| event.topic == topic && event.kind == "connection.told");
        mine.map(|event| (event.data["name"].as_str().unwrap().to_owned(), event.data["data"].clone()))
            .collect()
    }

    pub(crate) async fn serve(&self) -> Client {
        self.client(&self.key).await
    }

    pub(crate) async fn client(&self, key: &str) -> Client {
        Client::new(&self.address().await, Some(key.to_owned()))
    }

    pub(crate) async fn address(&self) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let web = Web::new(self.hub.store.clone());
        let app = routes(&web, &self.hub.files).with_state(web);
        tokio::spawn(async move { axum::serve(listener, app).await });
        url
    }

    pub(crate) async fn last_events(&self) -> u64 {
        match self.hub.store.events_after(0, 10_000).await.unwrap() {
            Replay::Events(events) => events.last().map_or(0, |event| event.seq),
            Replay::Reset => 0,
        }
    }
}

pub(crate) async fn connect(hub: &Hub, rights: Rights) -> (ConnectionId, String) {
    static NUMBER: AtomicU32 = AtomicU32::new(1);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("planner {number}");
    hub.write(move |tx| add_connection(tx, User, &name, rights)).await.unwrap()
}

/// A bot of another system that the user robin has linked.
pub(crate) async fn linked(hub: &Hub, rights: Rights, writers: Writers) -> (ConnectionId, String) {
    let bot = NewBot {
        code: "helper".into(),
        name: "Helper".into(),
        description: String::new(),
        picture: None,
        writers,
    };
    let made = hub.write(move |tx| {
        let link = add_link(tx, User, "Northwind", person("robin"))?;
        add_bot(tx, User, link, bot, rights)
    });
    made.await.unwrap()
}

pub(crate) fn person(id: &str) -> Person {
    Person { id: id.into(), name: format!("Name of {id}") }
}

pub(crate) fn form(text: &str) -> Value {
    let schema = json!({ "type": "object", "properties": { "name": { "type": "string" } } });
    json!({ "kind": "form", "message": text, "schema": schema })
}

pub(crate) fn permission() -> Value {
    let choices = [("yes", "allow_once"), ("always", "allow_always"), ("no", "reject_once")];
    let choices = choices.map(|(id, kind)| json!({ "optionId": id, "name": id, "kind": kind }));
    json!({ "kind": "permission", "tool_call": { "title": "rm x" }, "choices": choices })
}

/// A client of the newest version, which knows the extensions if `knows` says so.
pub(crate) async fn mcp(client: &Client, method: &str, mut params: Value, knows: bool) -> (u16, Value) {
    let extensions = json!({ "io.modelcontextprotocol/tasks": {} });
    let capabilities = if knows { json!({ "extensions": extensions }) } else { json!({}) };
    params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(VERSION);
    params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = capabilities;
    let name =
        ["name", "uri", "taskId"].iter().find_map(|field| params[field].as_str().map(ToOwned::to_owned));
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let mut request = client.request(Method::POST, "/mcp").json(&message);
    request = request.header("mcp-protocol-version", VERSION).header("mcp-method", method);
    if let Some(name) = name {
        request = request.header("mcp-name", name);
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let mut answer: Value = response.json().await.unwrap();
    let part = if answer["result"].is_null() { "error" } else { "result" };
    (status, answer[part].take())
}

pub(crate) async fn tool(client: &Client, name: &str, arguments: Value) -> Value {
    let (status, mut result) =
        mcp(client, "tools/call", json!({ "name": name, "arguments": arguments }), false).await;
    assert_eq!(status, 200, "{result}");
    result["structuredContent"].take()
}

pub(crate) const PROJECT: NewRequest = NewRequest {
    kind: Kind::Project,
    text: String::new(),
    title: None,
    to: None,
    repository: None,
    machine: None,
    harness: None,
    workers: Some(2),
    tokens: Some(50),
    hops: 0,
    voice: Voice { from: None, tags: Vec::new() },
};
