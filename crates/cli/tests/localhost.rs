//! `localhost` on the device of an app leads to the ports of a worker. Its network is its own, like another computer's.
#![cfg(target_os = "linux")]

use std::{collections::BTreeSet, sync::Arc};

use futures_util::future::join_all;
use huxflux_kernel::WorkspaceId;
use huxflux_testkit::{Client, Port};
use huxflux_tunnel::App;
use huxflux_viewer::{Chosen, Hub, Localhost, LocalhostState, LocalhostStatus, PortState, Way, localhost};
use reqwest::{Method, Response, redirect::Policy};
use serde_json::{Value, json};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    process::Child,
    time::timeout,
};

use crate::{
    away::{cuttable, pair_with},
    previews::{echoes, until_ended},
    remote::relay,
    support::{Computer, SOON, agent, machine, say, until},
};

/// A website and its API at two ports, as strict as in production.
const APP: &str = include_str!("localhost_app.py");
pub(crate) const BIG: usize = 32 << 20;

pub(crate) struct Elsewhere {
    pub(crate) computer: Computer,
    _hub: Child,
    _runner: Child,
    _relay: Child,
    pub(crate) client: Client,
    machine: String,
    worker: String,
    pub(crate) workspace: WorkspaceId,
    pub(crate) folder: std::path::PathBuf,
    /// Free on this device, and the worker's servers have the same ones.
    pub(crate) site: u16,
    pub(crate) api: u16,
    _held: [Port; 2],
}

impl Elsewhere {
    pub(crate) async fn new() -> Self {
        let computer = Computer::new().await;
        let (hub, runner) = (computer.start(&["hub"]).await, computer.start(&["runner"]).await);
        let ((relay, url), client) = (relay().await, computer.client().await);
        client.post("/v1/remote", &json!({ "relay": url })).await;
        let machine = machine(&client).await;
        let access = json!({ "runs_in": "machine", "level": "limited" });
        client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
        let worker = agent(&client, &machine).await;
        let all = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await;
        let held = [Port::hold(), Port::hold()];
        let [site, api] = [held[0].address.port(), held[1].address.port()];
        let new = Self {
            computer,
            _hub: hub,
            _runner: runner,
            _relay: relay,
            client,
            machine,
            worker,
            workspace: all[0]["id"].as_str().unwrap().parse().unwrap(),
            folder: all[0]["folder"].as_str().unwrap().into(),
            site,
            api,
            _held: held,
        };
        fs::write(new.folder.join("app.py"), APP).await.unwrap();
        new.serve("first").await;
        new
    }

    /// Ends what the worker ran before.
    async fn serve(&self, name: &str) {
        let (site, api) = (self.site, self.api);
        let script = format!(
            "shell [ -f pid ] && kill $(cat pid); setsid python3 app.py {site} {api} {name} >log 2>&1 & echo $! > pid\n\
             shell until curl -s localhost:{site}/who | grep -q {name}; do sleep 0.05; done\nsay serves {name}"
        );
        say(&self.client, &self.worker, &script).await;
        let path = format!("/v1/agents/{}/transcript", self.worker);
        let has_ended = |all: &Value| {
            let text = all[0]["content"]["text"].as_str().unwrap_or_default();
            all[0]["kind"] == "text" && text.ends_with(&format!("serves {name}"))
        };
        until(&self.client, &path, has_ended).await;
    }

    async fn pair(&self) -> (App, String, String) {
        pair_with(&self.client).await
    }

    pub(crate) async fn use_it(&self, chosen: Chosen) -> (Localhost, String) {
        let (app, token, id) = self.pair().await;
        (localhost(Arc::new(Hub::new(app, &token.into()).unwrap()), self.workspace, chosen), id)
    }

    pub(crate) async fn both(&self) -> (Localhost, String) {
        let used = self.use_it(Chosen::All).await;
        self.until_forwarded(&used.0).await;
        used
    }

    async fn until_forwarded(&self, used: &Localhost) {
        let forwarded = [self.site, self.api].map(|port| (port, PortState::Forwarded { at: port }));
        until_state(used, |state| {
            state.status == LocalhostStatus::On && forwarded.iter().all(|one| ports(state).contains(one))
        })
        .await;
    }
}

pub(crate) fn ports(state: &LocalhostState) -> Vec<(u16, PortState)> {
    state.ports.iter().map(|one| (one.port, one.state)).collect()
}

async fn until_state(used: &Localhost, fits: impl Fn(&LocalhostState) -> bool) -> LocalhostState {
    let mut state = used.state();
    let waiting = async {
        while !fits(&state) {
            state = used.next(&state).await.unwrap();
        }
    };
    let fitted = timeout(SOON, waiting).await.is_ok();
    assert!(fitted, "it stays {:?}", used.state());
    state
}

pub(crate) fn browser() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().redirect(Policy::none()).pool_max_idle_per_host(0).build().unwrap()
}

pub(crate) async fn try_get(port: u16, path: &str) -> reqwest::Result<Response> {
    browser().get(format!("http://localhost:{port}{path}")).send().await
}

pub(crate) async fn get(port: u16, path: &str) -> String {
    try_get(port, path).await.unwrap().text().await.unwrap()
}

/// As for live reload.
pub(crate) async fn socket(port: u16) -> TcpStream {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let ask = format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\nUpgrade: websocket\r\n\r\n");
    socket.write_all(ask.as_bytes()).await.unwrap();
    let mut heard = Vec::new();
    while !heard.ends_with(b"\r\n\r\n") {
        heard.push(timeout(SOON, socket.read_u8()).await.unwrap().unwrap());
    }
    socket
}

#[tokio::test(flavor = "multi_thread")]
async fn a_website_and_its_api_work_as_on_the_workers_computer() {
    let place = Elsewhere::new().await;
    let (site, api) = (place.site, place.api);
    assert!(try_get(site, "/").await.is_err(), "nothing listens on this device");
    let (used, _) = place.both().await;
    let headers =
        browser().get(format!("http://localhost:{api}/headers")).header("origin", "http://x.example");
    let seen = headers.header("cookie", "a=1").send().await.unwrap();
    assert!(seen.headers().get("access-control-allow-origin").is_none(), "{seen:?}");
    let seen = seen.text().await.unwrap().to_lowercase();
    for line in [format!("host: localhost:{api}"), "origin: http://x.example".into(), "cookie: a=1".into()] {
        assert!(seen.contains(&line), "{seen}");
    }
    assert!(!seen.contains("forwarded") && !seen.contains("huxflux"), "{seen}");
    let has_v6 = TcpListener::bind("[::1]:0").await.is_ok();
    for host in ["127.0.0.1", "[::1]"].into_iter().take(1 + usize::from(has_v6)) {
        let who = browser().get(format!("http://{host}:{site}/who")).send().await.unwrap();
        assert_eq!(who.text().await.unwrap(), "first", "{host}");
    }
    let login = browser().post(format!("http://localhost:{api}/login")).send().await.unwrap();
    assert_eq!(login.headers()["location"].to_str().unwrap(), format!("http://localhost:{api}/welcome"));
    assert!(login.headers()["set-cookie"].to_str().unwrap().starts_with("session=secret; HttpOnly"));

    assert_eq!(get(site, "/big").await.len(), BIG);
    let sent =
        browser().post(format!("http://localhost:{api}/")).body(vec![1; BIG / 4]).send().await.unwrap();
    assert_eq!(sent.text().await.unwrap(), (BIG / 4).to_string());
    let many = join_all((0..60).map(|_| get(api, "/who"))).await;
    assert!(many.iter().all(|who| who == "first"), "{many:?}");
    let mut live = socket(site).await;
    assert!(echoes(&mut live).await);

    // The worker swaps its server, and the port stays.
    place.serve("second").await;
    place.until_forwarded(&used).await;
    assert_eq!(get(site, "/who").await, "second");
    assert!(!echoes(&mut live).await, "it was connected to the old one");

    // Nothing else tells this app that ports close and open later.
    say(&place.client, &place.worker, "shell kill $(cat pid); rm pid\nsay stopped").await;
    until_state(&used, |state| state.ports.is_empty()).await;
    assert!(try_get(site, "/").await.is_err());
    place.serve("third").await;
    place.until_forwarded(&used).await;
    assert_eq!(get(site, "/who").await, "third");

    used.choose(Chosen::Only(BTreeSet::from([api, 9]))).await.unwrap();
    let state = until_state(&used, |state| ports(state).contains(&(9, PortState::Waiting))).await;
    assert!(ports(&state).contains(&(site, PortState::NotChosen)), "{state:?}");
    assert!(try_get(site, "/").await.is_err());
    assert_eq!(get(api, "/who").await, "third");
    drop(used);
    until(&place.client, "/v1/localhost", |list| *list == json!([])).await;
    assert!(try_get(api, "/").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_of_this_device_is_never_taken_from_its_program() {
    let place = Elsewhere::new().await;
    let theirs = TcpListener::bind(("127.0.0.1", place.site)).await.unwrap();
    let (used, _) = place.use_it(Chosen::All).await;
    let is_taken =
        |state: &LocalhostState| ports(state).iter().any(|one| matches!(one.1, PortState::Taken { .. }));
    let state = until_state(&used, is_taken).await;
    let own = ports(&state).into_iter().find(|(port, _)| *port == place.site).unwrap().1;
    let PortState::Taken { at, free: Some(free) } = own else { panic!("{own:?}") };
    assert!(at == place.site && free != place.api, "{state:?}");
    used.put(place.site, free).await.unwrap();
    until_state(&used, |state| ports(state).contains(&(place.site, PortState::Forwarded { at: free }))).await;
    assert_eq!(get(free, "/who").await, "first");
    drop(theirs);
    used.put(place.site, place.site).await.unwrap();
    place.until_forwarded(&used).await;
    assert_eq!(get(place.site, "/who").await, "first");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_app_that_turned_it_on_gets_in_and_only_to_this_workspace() {
    let place = Elsewhere::new().await;
    let mut events = place.client.follow("?topics=localhost").await;
    let (used, id) = place.both().await;
    let list = place.client.get("/v1/localhost").await.1;
    assert_eq!((&list[0]["client"], &list[0]["workspace"]), (&json!(id), &json!(place.workspace)));
    let path =
        |port: u16| format!("/v1/localhost/{}/ports/{port}/connections", list[0]["id"].as_str().unwrap());

    // Another app, another service of this machine, and the port of another worker on it.
    let (other, token, _) = place.pair().await;
    let other = Hub::new(other, &token.into()).unwrap();
    let refused = other.ask::<Value>(Method::POST, &path(place.site), &json!({})).await.unwrap_err();
    assert!(refused.to_string().contains("localhost_not_found"), "{refused}");
    let neighbour = agent(&place.client, &place.machine).await;
    let (service, theirs) = (TcpListener::bind("127.0.0.1:0").await.unwrap(), Port::hold().address.port());
    let script = format!("shell setsid python3 -m http.server {theirs} >/dev/null 2>&1 & sleep 1\nsay up");
    say(&place.client, &neighbour, &script).await;
    let has = |port: u16| move |list: &Value| list.to_string().contains(&format!("\"port\":{port}"));
    until(&place.client, "/v1/processes", has(theirs)).await;
    let (app, token, _) = place.pair().await;
    let own = Hub::new(app, &token.into()).unwrap();
    let _told = own.follow(json!({ "workspace": place.workspace })).await.unwrap();
    let list = until(&place.client, "/v1/localhost", |list| list[1].is_object()).await;
    let own_id = list[1]["id"].as_str().unwrap();
    for port in [theirs, service.local_addr().unwrap().port(), place.computer.address.port()] {
        let path = format!("/v1/localhost/{own_id}/ports/{port}/connections");
        let refused = own.ask::<Value>(Method::POST, &path, &json!({})).await.unwrap_err();
        assert!(refused.to_string().contains("server_not_found"), "{port}: {refused}");
    }

    let mut live = socket(place.site).await;
    assert!(echoes(&mut live).await);
    place.client.send(Method::DELETE, &format!("/v1/clients/{id}"), &Value::Null).await;
    until_ended(&mut live).await;
    // The hub says why, unless it cut the connection before that.
    let has_ended = |state: &LocalhostState| match &state.status {
        LocalhostStatus::Off { code, .. } => code == "closed",
        status => matches!(status, LocalhostStatus::Away { .. }),
    };
    until_state(&used, has_ended).await;
    assert!(try_get(place.site, "/").await.is_err());
    for kind in ["localhost.opened", "localhost.opened", "localhost.closed"] {
        assert_eq!(timeout(SOON, events.next()).await.unwrap().unwrap().kind, kind);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_ends_when_somebody_ends_it_or_the_workspace_goes_away() {
    let place = Elsewhere::new().await;
    for reason in ["closed", "workspace_gone"] {
        let (used, _) = place.both().await;
        let mut live = socket(place.site).await;
        if reason == "closed" {
            let list = place.client.get("/v1/localhost").await.1;
            let path = format!("/v1/localhost/{}", list[0]["id"].as_str().unwrap());
            assert_eq!(place.client.send(Method::DELETE, &path, &Value::Null).await.0.as_u16(), 204);
        } else {
            let path = format!("/v1/workspaces/{}/remove", place.workspace);
            place.client.post(&path, &json!({ "discard_changes": true })).await;
        }
        let state = until_state(&used, |state| matches!(state.status, LocalhostStatus::Off { .. })).await;
        let LocalhostStatus::Off { code, .. } = state.status else { panic!() };
        assert_eq!(code, reason);
        assert!(!echoes(&mut live).await && try_get(place.site, "/").await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_after_the_network_was_lost() {
    let place = Elsewhere::new().await;
    let (mut app, token, _) = place.pair().await;
    let network = cuttable(&mut app).await;
    let used = localhost(Arc::new(Hub::new(app, &token.into()).unwrap()), place.workspace, Chosen::All);
    place.until_forwarded(&used).await;
    let mut live = socket(place.site).await;
    assert!(echoes(&mut live).await);
    network.send(false).unwrap();
    until_ended(&mut live).await;
    let away = until_state(&used, |state| matches!(state.status, LocalhostStatus::Away { .. })).await;
    assert!(ports(&away).contains(&(place.site, PortState::Forwarded { at: place.site })), "{away:?}");
    assert!(try_get(place.site, "/").await.is_err(), "no page of ours instead");
    network.send(true).unwrap();
    place.until_forwarded(&used).await;
    assert_eq!(get(place.site, "/who").await, "first");
}
