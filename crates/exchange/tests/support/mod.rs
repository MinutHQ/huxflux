pub(crate) mod apps;

use std::{collections::BTreeMap, time::Duration};

use axum::Extension;
use huxflux_access::{KeyContent, KeyReach, add_artifact_key};
use huxflux_agents::{AgentsListener, NewAgent, create_agent};
use huxflux_artifacts::{
    Incoming, NewVersion, Published, ReceivedFile, Target, Visitor, allow_agents, history, publish_artifact,
    receive_version,
};
use huxflux_commonartifacts::Rights;
use huxflux_exchange::home_routes;
use huxflux_files::{Who, save_file, stop_using};
use huxflux_kernel::{AgentId, ArtifactId, ArtifactKeyId, FileHash, MachineId, Result};
use huxflux_policy::{
    Attempted,
    Caller::{self, User},
    Subject,
};
use huxflux_store::Tx;
use huxflux_tasks::TasksListener;
use huxflux_testkit::Hub;
use huxflux_web::Web;
use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// A hub as others reach it over the protocol, with a key for everything there.
pub(crate) struct Home {
    pub(crate) hub: Hub,
    pub(crate) url: String,
    pub(crate) token: String,
    http: reqwest::Client,
}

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
        huxflux_tasks::MIGRATIONS,
        huxflux_projects::MIGRATIONS,
        huxflux_exchange::MIGRATIONS,
    ];
    huxflux_testkit::hub_with_files(&migrations, |files| TasksListener(AgentsListener::new(files.clone())))
}

/// The key of another system.
pub(crate) async fn key(hub: &Hub, name: &str, reach: KeyReach, can: Rights) -> (ArtifactKeyId, String) {
    let new = KeyContent { name: name.into(), reach, can };
    hub.write(move |tx| add_artifact_key(tx, User, new)).await.unwrap()
}

pub(crate) async fn home() -> Home {
    let hub = hub();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let web = Web::new(hub.store.clone());
    let app = home_routes(&web).layer(Extension(hub.files.clone())).with_state(web);
    tokio::spawn(async move { axum::serve(listener, app).await });
    let token = key(&hub, "Laptop", KeyReach::Everything, Rights::all()).await.1;
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(20)).build().unwrap();
    Home { hub, url, token, http }
}

impl Home {
    /// Without the token.
    pub(crate) fn plain(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}{path}", self.url))
    }

    /// For the person.
    pub(crate) fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        let path = format!("/common-artifacts/v1{path}");
        self.plain(method, &path).bearer_auth(&self.token).header("common-artifacts-for", "person")
    }

    /// For an agent of the person.
    pub(crate) fn agent(&self, method: Method, path: &str) -> RequestBuilder {
        let path = format!("/common-artifacts/v1{path}");
        self.plain(method, &path).bearer_auth(&self.token).header("common-artifacts-agent", "Report")
    }

    pub(crate) async fn get(&self, path: &str) -> Value {
        ok(self.ask(Method::GET, path)).await
    }

    pub(crate) async fn upload(&self, content: &str) -> String {
        let hash = FileHash::of(content.as_bytes()).to_string();
        let path = format!("/spaces/general/files/{hash}");
        ok(self.ask(Method::PUT, &path).body(content.to_owned())).await;
        hash
    }

    pub(crate) async fn agent_uploads(&self, content: &str) {
        let path = format!("/spaces/general/files/{}", FileHash::of(content.as_bytes()));
        ok(self.agent(Method::PUT, &path).body(content.to_owned())).await;
    }

    /// A page with this content, as an agent or person sends it.
    pub(crate) async fn package(&self, html: &str, data: Value) -> String {
        let hash = self.upload(html).await;
        let file = json!({ "path": "index.html", "type": "text/html", "size": html.len(), "sha256": hash });
        let mut manifest = json!({
            "format": 1, "kind": "html", "title": "Page", "entry": "index.html", "text": "a", "files": [file],
        });
        if data.is_object() {
            manifest["data"] = data;
        }
        manifest.to_string()
    }

    /// Pushes a new one and allows agents everything.
    pub(crate) async fn push(&self, html: &str, data: Value) -> Value {
        let content = json!({ "space": "general", "manifest": self.package(html, data).await });
        let request = self.ask(Method::POST, "/artifacts").header("idempotency-key", html).json(&content);
        let made = ok(request).await;
        let id = made["id"].as_str().unwrap().parse().unwrap();
        self.hub.write(move |tx| allow_agents(tx, User, id, &Rights::all())).await.unwrap();
        made
    }
}

pub(crate) async fn created(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    assert_eq!(response.status().as_u16(), 201);
    response.json().await.unwrap()
}

pub(crate) async fn ok(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    let (status, text) = (response.status(), response.text().await.unwrap());
    assert!(status.is_success(), "{status} {text}");
    if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap() }
}

/// The status and code of a refusal, which always has the same form.
pub(crate) async fn refused(request: RequestBuilder) -> (u16, String) {
    let (status, problem) = problem(request).await;
    (status, problem["code"].as_str().unwrap().into())
}

pub(crate) async fn problem(request: RequestBuilder) -> (u16, Value) {
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    assert_eq!(header(&response, "content-type"), "application/problem+json", "{status}");
    let problem: Value = response.json().await.unwrap();
    assert_eq!(problem["status"], status);
    (status, problem)
}

pub(crate) fn header(response: &Response, name: &str) -> String {
    response.headers().get(name).map(|value| value.to_str().unwrap().to_owned()).unwrap_or_default()
}

/// The next version there, as another person's app sends it.
pub(crate) async fn next_there(home: &Home, there: &Value, html: &str) -> RequestBuilder {
    let path = format!("/artifacts/{}", there["id"].as_str().unwrap());
    let current = home.get(&path).await["current"].clone();
    let content = json!({ "basedOn": current, "manifest": home.package(html, Value::Null).await });
    home.ask(Method::POST, &format!("{path}/versions")).json(&content)
}

fn save(tx: &mut Tx<'_>, hub: &huxflux_files::Files, html: &str, from: Who) -> Result<FileHash> {
    let hash = save_file(tx, hub, html.as_bytes(), from, "upload")?.hash;
    stop_using(tx, "upload")?;
    Ok(hash)
}

fn page(html: &str, hash: FileHash) -> String {
    let file = json!({ "path": "index.html", "type": "text/html", "size": html.len(), "sha256": hash });
    json!({
        "format": 1, "kind": "html", "title": "Page", "entry": "index.html", "text": "a", "files": [file],
    })
    .to_string()
}

/// One whose home is this hub.
pub(crate) async fn own_page(hub: &Hub, html: &'static str) -> ArtifactId {
    let files = hub.files.clone();
    let made = hub.write(move |tx| {
        let manifest = page(html, save(tx, &files, html, Who::User)?);
        let target = Target::New { project: None, key: html.into() };
        receive_version(tx, &Visitor::USER, &Incoming { target, manifest })
    });
    made.await.unwrap().unwrap().id
}

/// Its next version, sent by another app of the user.
pub(crate) async fn next_here(hub: &Hub, id: ArtifactId, html: &'static str) {
    let files = hub.files.clone();
    let made = hub.write(move |tx| {
        let manifest = page(html, save(tx, &files, html, Who::User)?);
        let based_on = history(tx.connection(), &Visitor::USER, id)?.first().map(|newest| newest.id.clone());
        receive_version(
            tx,
            &Visitor::USER,
            &Incoming { target: Target::Next { artifact: id, based_on }, manifest },
        )
    });
    made.await.unwrap().unwrap();
}

/// An agent on a machine of its own.
#[derive(Clone, Copy)]
pub(crate) struct Worker {
    pub(crate) agent: AgentId,
    machine: MachineId,
}

pub(crate) async fn worker(hub: &Hub) -> Worker {
    let machine = hub.pair().await;
    let new = NewAgent {
        account: None,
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
    match hub.write(move |tx| create_agent(tx, User, new)).await.unwrap() {
        Attempted::Done(agent) => Worker { agent, machine },
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

impl Worker {
    pub(crate) fn caller(self) -> Caller {
        Caller::Agent(Subject { agent: self.agent, project: None })
    }

    pub(crate) async fn page(self, hub: &Hub, html: &'static str) -> ArtifactId {
        self.saving_page(hub, html, Value::Null).await
    }

    /// One that saves something.
    pub(crate) async fn saving_page(self, hub: &Hub, html: &'static str, data: Value) -> ArtifactId {
        let data = serde_json::from_value(data).unwrap();
        let files = hub.files.clone();
        let made: Result<Published> = hub
            .write(move |tx| {
                let hash = save(tx, &files, html, Who::Machine(self.machine))?;
                let files = vec![ReceivedFile { path: "index.html".into(), hash }];
                let title = Some("Sales".into());
                let new = NewVersion { title, text: Some("a".into()), files, data, ..NewVersion::default() };
                publish_artifact(tx, self.caller(), &new)
            })
            .await;
        made.unwrap().id
    }
}
