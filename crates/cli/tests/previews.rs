//! A server in a workspace, as a browser sees it: a real hub, runner and server, and only HTTP in between.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use huxflux_testkit::{Client, Port};
use reqwest::{Method, Response, header};
use serde_json::{Value, json};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};

use crate::{
    support::until,
    workbench::{Bench, bench, running},
};

const SOON: Duration = Duration::from_secs(10);

/// Says who asks, sends what is in a file, or lets the browser take over the connection.
const SERVER: &str = r#"
import http.server, sys, time
sent = [0]
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers["Upgrade"]:
            self.connection.sendall(b"HTTP/1.1 101 x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
            while data := self.connection.recv(1000):
                self.connection.sendall(data)
            self.close_connection = True
            return
        if self.path in ("/events", "/endless"):
            self.send_response(200)
            self.end_headers()
            number = 0
            while True:
                part = f"data: {number}\n\n".encode() if self.path == "/events" else bytes(1 << 16)
                self.wfile.write(part)
                if self.path == "/events":
                    time.sleep(0.2)
                else:
                    sent[0] += len(part)
                number += 1
        bodies = {"/big": lambda: open("big", "rb").read(), "/file": lambda: bytes(20000), "/sent": lambda: str(sent[0]).encode()}
        self.answer(bodies.get(self.path, lambda: str(self.headers).encode())())
    def do_POST(self):
        if self.path == "/stall":
            time.sleep(1000)
        left = length = int(self.headers["Content-Length"])
        while left:
            left -= len(self.rfile.read(min(left, 1 << 16)))
        self.answer(str(length).encode())
    def answer(self, body):
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
"#;
pub(crate) const BIG: usize = 32 * 1024 * 1024;

pub(crate) struct Shown {
    http: reqwest::Client,
    preview: Value,
    cookie: String,
}

impl Shown {
    /// Browsers find these names by themselves. This looks at the same address.
    fn at(preview: &Value) -> (String, String) {
        let host = preview["origin"].as_str().unwrap().strip_prefix("http://").unwrap().to_owned();
        (format!("http://127.0.0.1:{}", host.rsplit_once(':').unwrap().1), host)
    }

    pub(crate) async fn enter(opened: &Value) -> Self {
        let (preview, http) =
            (opened["preview"].clone(), reqwest::Client::builder().no_proxy().build().unwrap());
        let (at, host) = Self::at(&preview);
        let url = opened["link"]["url"].as_str().unwrap().replace(&format!("http://{host}"), &at);
        let answer = http.get(url).header("host", host).send().await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        let cookie = answer.headers()[header::SET_COOKIE].to_str().unwrap();
        let cookie = cookie.split(';').next().unwrap().to_owned();
        Self { http, preview, cookie }
    }

    async fn try_get(&self, path: &str) -> reqwest::Result<Response> {
        let (at, host) = Self::at(&self.preview);
        let request =
            self.http.get(format!("{at}{path}")).header("host", host).header("cookie", &self.cookie);
        request.header("sec-fetch-site", "same-origin").header("accept-encoding", "identity").send().await
    }

    pub(crate) async fn get(&self, path: &str) -> Response {
        self.try_get(path).await.unwrap()
    }

    /// Over a new connection. The ones from before end with the preview, maybe just while a request is on its way.
    pub(crate) async fn get_anew(&self, path: &str) -> Response {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (preview, cookie) = (self.preview.clone(), self.cookie.clone());
        Self { http, preview, cookie }.get(path).await
    }

    pub(crate) async fn post(&self, path: &str, content: Vec<u8>) -> Response {
        self.try_post(path, content).await.unwrap()
    }

    pub(crate) async fn try_post(&self, path: &str, content: Vec<u8>) -> reqwest::Result<Response> {
        let (at, host) = Self::at(&self.preview);
        let request = self.http.post(format!("{at}{path}")).header("origin", format!("http://{host}"));
        request.header("host", host).header("cookie", &self.cookie).body(content).send().await
    }

    /// A connection that the server took over, as for live reload.
    pub(crate) async fn socket(&self) -> TcpStream {
        let (at, host) = Self::at(&self.preview);
        let mut socket = TcpStream::connect(at.strip_prefix("http://").unwrap()).await.unwrap();
        let cookie = &self.cookie;
        let ask = format!(
            "GET / HTTP/1.1\r\nhost: {host}\r\norigin: http://{host}\r\ncookie: {cookie}\r\nconnection: upgrade\r\nupgrade: websocket\r\n\r\n"
        );
        socket.write_all(ask.as_bytes()).await.unwrap();
        let mut heard = Vec::new();
        while !heard.ends_with(b"\r\n\r\n") {
            heard.push(timeout(SOON, socket.read_u8()).await.unwrap().unwrap());
        }
        assert!(heard.starts_with(b"HTTP/1.1 101"));
        socket
    }

    /// `false` once nothing listens there.
    async fn is_open(&self) -> bool {
        self.try_get("/").await.is_ok()
    }

    async fn until_closed(&self) {
        let waiting = async {
            while self.is_open().await {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(SOON, waiting).await.expect("it should close");
    }
}

/// `false` once the connection has ended.
pub(crate) async fn echoes(socket: &mut TcpStream) -> bool {
    let mut echo = [0; 6];
    let asked = socket.write_all(b"reload").await;
    let heard = timeout(SOON, socket.read_exact(&mut echo)).await.expect("an answer or the end");
    asked.is_ok() && heard.is_ok() && &echo == b"reload"
}

/// For what the hub hears of only a moment after the answer.
pub(crate) async fn until_ended(socket: &mut TcpStream) {
    timeout(SOON, async { while echoes(socket).await {} }).await.expect("the connection ends");
}

/// Starts the server in a terminal, as a user does, and says what to open.
pub(crate) async fn serve(bench: &Bench) -> Value {
    fs::write(bench.folder.join("server.py"), SERVER).await.unwrap();
    fs::write(bench.folder.join("big"), vec![7; BIG]).await.unwrap();
    let held = Port::hold();
    let port = held.address.port();
    let new = json!({ "size": { "columns": 80, "rows": 24 } });
    let terminals = format!("{}/terminals", bench.path);
    let id = bench.client.post(&terminals, &new).await["id"].as_str().unwrap().to_owned();
    let text = format!("python3 server.py {port}\r");
    bench.client.post(&format!("{terminals}/{id}/input"), &json!({ "text": text })).await;
    let is_it = |process: &&Value| process["ports"][0]["port"] == port;
    let found = |list: &Value| list["processes"].as_array().unwrap().iter().any(|process| is_it(&process));
    let list = running(&bench.client, "", found).await;
    let shown = list["processes"].as_array().unwrap().iter().find(is_it).unwrap();
    json!({ "workspace": shown["workspace"], "process": shown["id"], "port": port })
}

async fn open(client: &Client, wanted: &Value) -> Value {
    client.post("/v1/previews", wanted).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_shown_until_its_workspace_goes_away() {
    let bench = bench().await;
    let wanted = serve(&bench).await;
    let mut events = bench.client.follow("?topics=preview").await;
    let opened = open(&bench.client, &wanted).await;
    let shown = Shown::enter(&opened).await;
    assert_eq!(bench.client.get("/v1/previews").await.1, json!([shown.preview]));
    let port = &wanted["port"];
    let seen = shown.get("/").await.text().await.unwrap();
    assert!(seen.contains(&format!("host: localhost:{port}")), "{seen}");
    assert!(!seen.to_lowercase().contains("huxflux"), "nothing of the hub: {seen}");
    assert_eq!(shown.get("/big").await.bytes().await.unwrap().len(), BIG);

    let mut socket = shown.socket().await;
    assert!(echoes(&mut socket).await);

    let discard = json!({ "discard_changes": true });
    bench.client.post(&format!("{}/remove", bench.path), &discard).await;
    shown.until_closed().await;
    assert!(!echoes(&mut socket).await, "open connections end too");
    assert_eq!(bench.client.get("/v1/previews").await.1, json!([]));
    for kind in ["preview.opened", "preview.closed"] {
        let event = timeout(SOON, events.next()).await.unwrap().unwrap();
        assert_eq!(event.kind, kind);
        assert!(!event.data.to_string().contains("key="), "links are for the one who asked");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_app_opened_ends_with_the_access_of_the_app() {
    let bench = bench().await;
    let wanted = serve(&bench).await;
    let code = bench.client.post("/v1/pairing-codes", &json!({ "device": "client" })).await["code"].take();
    let nobody = Client::new(bench.client.url(), None);
    let phone = nobody.post("/v1/clients/pair", &json!({ "code": code, "name": "phone" })).await;
    let app = Client::new(bench.client.url(), Some(phone["token"].as_str().unwrap().into()));
    let (theirs, own) = (open(&app, &wanted).await, open(&bench.client, &wanted).await);
    assert_eq!(theirs["preview"], own["preview"]);
    let (theirs, own) = (Shown::enter(&theirs).await, Shown::enter(&own).await);
    assert_eq!(theirs.get("/").await.status().as_u16(), 200);
    let (mut their_socket, mut own_socket) = (theirs.socket().await, own.socket().await);
    assert!(echoes(&mut their_socket).await && echoes(&mut own_socket).await);

    let path = format!("/v1/clients/{}", phone["id"].as_str().unwrap());
    bench.client.send(Method::DELETE, &path, &Value::Null).await;
    let waiting = async {
        // Its open connections are cut, also in the middle of an answer.
        while !theirs.try_get("/").await.is_ok_and(|answer| answer.status().as_u16() == 403) {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
    assert!(!echoes(&mut their_socket).await);
    assert!(echoes(&mut own_socket).await, "another app loses nothing");
    assert_eq!(own.get("/").await.status().as_u16(), 200);

    let id = own.preview["id"].as_str().unwrap();
    let close =
        async || bench.client.send(Method::DELETE, &format!("/v1/previews/{id}"), &Value::Null).await.0;
    assert_eq!(close().await.as_u16(), 204);
    assert_eq!(close().await.as_u16(), 404);
    own.until_closed().await;
    let refused = bench.client.refused(Method::POST, &format!("/v1/previews/{id}/links"), &json!({})).await;
    assert_eq!(refused, (404, "preview_not_found".into()));
    let mut wrong = wanted;
    wrong["port"] = json!(9);
    let refused = bench.client.refused(Method::POST, "/v1/previews", &wrong).await;
    assert_eq!(refused, (404, "server_not_found".into()));
    until(&bench.client, "/v1/agents", |agents| agents[0].is_object()).await;
}

/// `cargo nextest run --release -p huxflux-cli --run-ignored=only previews::cost`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "only measures"]
async fn cost() {
    let bench = bench().await;
    let wanted = serve(&bench).await;
    let shown = Shown::enter(&open(&bench.client, &wanted).await).await;
    let mut times = Vec::new();
    for _ in 0..200 {
        let start = Instant::now();
        shown.get("/").await.bytes().await.unwrap();
        times.push(start.elapsed());
    }
    times.sort();
    let start = Instant::now();
    shown.get("/big").await.bytes().await.unwrap();
    let whole = start.elapsed();
    panic!("a small file takes {:?} ({:?} at worst), {BIG} bytes take {whole:?}", times[100], times[199]);
}
