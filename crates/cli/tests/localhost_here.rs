//! Servers of agents without limits, which anyone on their computer reaches. This is also how it is on a Mac.
#![cfg(unix)]

use std::{io, sync::Arc};

use futures_util::StreamExt;
use huxflux_kernel::WorkspaceId;
use huxflux_relay::{Limits, Relay, routes};
use huxflux_testkit::{Client, Phone, identity};
use huxflux_viewer::{Chosen, Hub, Local, LocalhostState, PortState, Refusal, Told, Way, localhost};
use reqwest::{Method, redirect::Policy};
use serde_json::{Value, json};
use tokio::{net::TcpListener, process::Child, time::timeout};

use crate::support::{Computer, SOON, agent, machine, say, until};

const SERVER: &str = r#"
import http.server, socket, sys
socket.getfqdn = lambda *_: "localhost"
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        body = bytes(8 << 20) if self.path == "/big" else ("Hello from " + self.headers["Host"]).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
"#;

struct Here {
    _computer: Computer,
    _all: Child,
    client: Client,
    workspace: WorkspaceId,
    process: String,
    port: u16,
}

async fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
}

impl Here {
    async fn new() -> Self {
        let computer = Computer::new().await;
        let all = computer.command(&["start"]).spawn().unwrap();
        let client = computer.client().await;
        let worker = agent(&client, &machine(&client).await).await;
        let place = until(&client, "/v1/workspaces", |all| all[0]["state"] == "ready").await[0].take();
        let folder = std::path::PathBuf::from(place["folder"].as_str().unwrap());
        tokio::fs::write(folder.join("server.py"), SERVER).await.unwrap();
        let port = free_port().await;
        let script = format!("shell nohup python3 server.py {port} >/dev/null 2>&1 &\nsay it runs");
        say(&client, &worker, &script).await;
        let found = |list: &Value| {
            let all = list["processes"].as_array().unwrap();
            all.iter().find(|one| one["ports"][0]["port"] == port).cloned()
        };
        let list = until(&client, "/v1/processes", |list| found(list).is_some()).await;
        Self {
            _computer: computer,
            _all: all,
            client,
            workspace: place["id"].as_str().unwrap().parse().unwrap(),
            process: found(&list).unwrap()["id"].as_str().unwrap().into(),
            port,
        }
    }

    /// An app that reaches the hub through a relay.
    async fn app(&self) -> Hub {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes(Relay::new(Limits::default()))).await });
        self.client.post("/v1/remote", &json!({ "relay": relay })).await;
        until(&self.client, "/v1/remote", |remote| remote["state"] == "connected").await;
        let link = self.client.post("/v1/remote/links", &Value::Null).await;
        let link = link["link"].as_str().unwrap().parse().unwrap();
        let mut phone = Phone::new(&link, identity()).await;
        phone.pair(&link).await;
        Hub::new((*phone.app).clone(), &phone.token.clone().unwrap().into()).unwrap()
    }
}

/// Doesn't find the word that the machine shows, as if this was another computer.
struct Blind(Hub);

#[async_trait::async_trait]
impl Way for Blind {
    async fn follow(&self, content: Value) -> Result<Told, Refusal> {
        let told = self.0.follow(content).await?;
        let blind = |piece: axum::body::Bytes| {
            String::from_utf8(piece.to_vec()).unwrap().replace(r#""word":""#, r#""word":"not "#).into()
        };
        Ok(told.map(move |piece| piece.map(blind)).boxed())
    }

    async fn pass(&self, path: &str, local: Local) -> io::Result<()> {
        self.0.pass(path, local).await
    }
}

async fn until_state(
    used: &huxflux_viewer::Localhost,
    port: u16,
    wanted: impl Fn(PortState) -> bool,
) -> PortState {
    let fits = |state: &LocalhostState| {
        state.ports.iter().find(|one| one.port == port).map(|one| one.state).filter(|state| wanted(*state))
    };
    let mut state = used.state();
    let waiting = async {
        loop {
            if let Some(found) = fits(&state) {
                return found;
            }
            state = used.next(&state).await.unwrap();
        }
    };
    timeout(SOON, waiting).await.unwrap_or_else(|_| panic!("it stays {:?}", used.state()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_on_this_computer_needs_nothing_and_from_elsewhere_it_is_forwarded() {
    let here = Here::new().await;
    let hub = here.app().await;
    let own = localhost(Arc::new(hub.clone()), here.workspace, Chosen::All);
    until_state(&own, here.port, |state| state == PortState::AlreadyHere).await;
    drop(own);

    let far = localhost(Arc::new(Blind(hub)), here.workspace, Chosen::All);
    let taken = until_state(&far, here.port, |state| matches!(state, PortState::Taken { .. })).await;
    let PortState::Taken { free: Some(free), .. } = taken else { panic!("{taken:?}") };
    far.put(here.port, free).await.unwrap();
    until_state(&far, here.port, |state| state == PortState::Forwarded { at: free }).await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let get = async |path: &str| {
        let answer = http.get(format!("http://localhost:{free}{path}")).send().await.unwrap();
        answer.bytes().await.unwrap()
    };
    assert_eq!(get("/").await, format!("Hello from localhost:{free}"));
    assert_eq!(get("/big").await.len(), 8 << 20);
    // Another program of this computer, which no agent started.
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let list = here.client.get("/v1/localhost").await.1;
    let path = format!("/v1/localhost/{}/ports/{other}/connections", list[0]["id"].as_str().unwrap());
    assert_eq!(here.client.refused(Method::POST, &path, &json!({})).await.1, "localhost_not_found");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_shows_it() {
    let here = Here::new().await;
    let wanted = json!({ "workspace": here.workspace, "process": here.process, "port": here.port });
    let opened = here.client.post("/v1/previews", &wanted).await;
    let origin = opened["preview"]["origin"].as_str().unwrap();
    let (host, port) = (origin.strip_prefix("http://").unwrap(), origin.rsplit_once(':').unwrap().1);
    let http = reqwest::Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
    // Not every system knows such names.
    let at = |url: &str| url.replace(origin, &format!("http://127.0.0.1:{port}"));
    let entered = http.get(at(opened["link"]["url"].as_str().unwrap())).header("host", host).send().await;
    let entered = entered.unwrap();
    let cookie = entered.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned();
    let page = http.get(at(&format!("{origin}/"))).header("host", host).header("cookie", cookie);
    let page = page.header("sec-fetch-site", "same-origin").send().await.unwrap();
    assert_eq!(page.text().await.unwrap(), format!("Hello from localhost:{}", here.port));
}
