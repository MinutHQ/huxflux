//! A real preview of a real server on this computer. Only the machine in between is missing.

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::ws::{Message, WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use futures_util::{StreamExt, stream};
use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_previews::{NewPreview, OpenedPreview, PreviewReach, Previews, Servers, Stream};
use huxflux_protocol::{
    ConnectServer, FindServer, FoundServer, OpenPort, PortReach, RunningProcess, ShownPlace, StartedBy,
};
use huxflux_store::{Clock, Store};
use huxflux_web::Web;
use reqwest::{Method, RequestBuilder, redirect::Policy};
use tempfile::TempDir;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};

const START: jiff::Timestamp = jiff::Timestamp::UNIX_EPOCH;

/// Who started what on this computer. Its processes are called like their starter.
#[derive(Default)]
pub(crate) struct Ports(pub(crate) Mutex<BTreeMap<u16, String>>);

#[async_trait::async_trait]
impl Servers for Ports {
    async fn find(&self, _: MachineId, wanted: FindServer) -> Result<FoundServer> {
        self.is_of(wanted.port, &wanted.process)?;
        Ok(FoundServer { starter: wanted.process, name: "server".into() })
    }

    async fn connect(&self, _: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>> {
        self.is_of(wanted.port, &wanted.starter)?;
        Ok(Box::new(TcpStream::connect(("127.0.0.1", wanted.port)).await?))
    }

    async fn list(&self, _: MachineId, workspace: WorkspaceId) -> Result<Vec<RunningProcess>> {
        let all = self.0.lock().unwrap();
        Ok(all.iter().map(|(port, name)| process(name, *port, workspace)).collect())
    }

    async fn show_place(&self, _: MachineId) -> Result<ShownPlace> {
        Ok(ShownPlace { port: 1, word: "here".into() })
    }
}

/// Workspaces are all the same one here.
fn process(name: &str, port: u16, workspace: WorkspaceId) -> RunningProcess {
    RunningProcess {
        id: name.into(),
        workspace,
        started_by: StartedBy::Agent,
        terminal: None,
        name: "server".into(),
        command: "server".into(),
        started_at_ms: 1,
        memory: 1,
        processes: 1,
        ports: vec![OpenPort { port, reach: PortReach::ThisComputer }],
        agent_idle_since_ms: None,
        left_running: false,
    }
}

impl Ports {
    fn is_of(&self, port: u16, starter: &str) -> Result<()> {
        if self.0.lock().unwrap().get(&port).is_some_and(|name| name == starter) {
            return Ok(());
        }
        Err(Error::not_found("server_not_found", "Nothing listens there."))
    }
}

pub(crate) struct Place {
    _folder: TempDir,
    pub(crate) web: Web,
    pub(crate) previews: Previews,
    pub(crate) ports: Arc<Ports>,
}

impl Place {
    pub(crate) fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let (store, _) =
            Store::open_with_clock(&folder.path().join("hub.db"), &[], Clock::stopped_at(START)).unwrap();
        let ports = Arc::new(Ports::default());
        let previews = Previews::new(Arc::<Ports>::clone(&ports));
        Self { _folder: folder, web: Web::new(store), previews, ports }
    }

    /// Serves [`app`] as somebody's program.
    pub(crate) async fn serve(&self, starter: &str) -> (u16, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        self.ports.0.lock().unwrap().insert(port, starter.into());
        (port, tokio::spawn(async move { axum::serve(listener, app(port)).await.unwrap() }))
    }

    pub(crate) async fn try_open(
        &self,
        starter: &str,
        port: u16,
        reach: PreviewReach,
    ) -> Result<OpenedPreview> {
        self.try_open_at(starter, port, reach, None).await
    }

    async fn try_open_at(
        &self,
        starter: &str,
        port: u16,
        reach: PreviewReach,
        address: Option<&str>,
    ) -> Result<OpenedPreview> {
        let (workspace, process) = (WorkspaceId::generate(), starter.into());
        let wanted = NewPreview {
            workspace,
            process,
            port,
            reach,
            address: address.map(Into::into),
            device_port: None,
        };
        self.previews.open(&self.web, "app", MachineId::generate(), wanted).await
    }

    /// Some computers for tests are in a public network, but have one of their own for containers.
    pub(crate) async fn open_in_network(&self, starter: &str, port: u16) -> OpenedPreview {
        for address in [None, Some("172.17.0.1")] {
            if let Ok(opened) = self.try_open_at(starter, port, PreviewReach::Network, address).await {
                return opened;
            }
        }
        panic!("This needs a computer in a private network. Without one, it is not a pass.");
    }

    /// Opens it, and goes there with a browser.
    pub(crate) async fn show(&self, starter: &str, port: u16) -> Browser {
        let opened = self.try_open(starter, port, PreviewReach::ThisComputer).await.unwrap();
        Browser::enter(&opened).await
    }
}

/// Sends what a browser would send from a page of the preview.
pub(crate) struct Browser {
    pub(crate) http: reqwest::Client,
    pub(crate) origin: String,
    pub(crate) cookie: String,
}

impl Browser {
    pub(crate) fn http(origin: &str) -> reqwest::Client {
        let address = reqwest::Url::parse(origin).unwrap();
        let (host, port) = (address.host_str().unwrap(), address.port().unwrap());
        // Browsers know this by themselves.
        let here = if host.ends_with(".localhost") { "127.0.0.1" } else { host };
        let here: SocketAddr = format!("{here}:{port}").parse().unwrap();
        let http =
            reqwest::Client::builder().no_proxy().redirect(Policy::none()).no_gzip().resolve(host, here);
        http.build().unwrap()
    }

    pub(crate) async fn enter(opened: &OpenedPreview) -> Self {
        let origin = opened.preview.origin.clone();
        let http = Self::http(&origin);
        let answer = http.get(&opened.link.url).header("sec-fetch-site", "cross-site").send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let cookie = answer.headers()[header::SET_COOKIE].to_str().unwrap().to_owned();
        assert!(cookie.ends_with("; Path=/; HttpOnly; SameSite=Strict"), "{cookie}");
        assert!(answer.text().await.unwrap().contains(r#"content="0;url=/""#));
        let cookie = cookie.split(';').next().unwrap().to_owned();
        Self { http, origin, cookie }
    }

    /// With its cookie, but nothing that says which page it comes from.
    pub(crate) fn bare(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}{path}", self.origin)).header("cookie", &self.cookie)
    }

    pub(crate) fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        self.bare(method, path).header("sec-fetch-site", "same-origin")
    }

    pub(crate) async fn get(&self, path: &str) -> reqwest::Response {
        self.ask(Method::GET, path).send().await.unwrap()
    }

    pub(crate) async fn text(&self, path: &str) -> String {
        self.get(path).await.text().await.unwrap()
    }
}

pub(crate) const BIG: usize = 20 * 1024 * 1024;

/// What a server for development does.
pub(crate) fn app(port: u16) -> Router {
    let own = format!("http://localhost:{port}");
    let page = format!(r#"<script src="{own}/a.js"></script>"#);
    let away = format!("{own}/login?to=1");
    Router::new()
        .route("/", get(async move || ([(header::CONTENT_TYPE, "text/html")], page)))
        .route("/headers", any(headers))
        .route("/away", get(async move || (StatusCode::FOUND, [(header::LOCATION, away)])))
        .route(
            "/upload",
            post(async |body: Body| {
                let mut length = 0;
                let mut parts = body.into_data_stream();
                while let Some(part) = parts.next().await {
                    length += part.unwrap().len();
                }
                length.to_string()
            }),
        )
        .route("/big", get(async || Bytes::from(vec![7; BIG])))
        .route("/news", get(news))
        .route(
            "/socket",
            get(async |socket: WebSocketUpgrade| {
                socket.on_upgrade(async |mut socket| {
                    while let Some(Ok(Message::Text(text))) = socket.recv().await {
                        socket.send(Message::Text(format!("{text}!").into())).await.unwrap();
                    }
                })
            }),
        )
}

/// Not as JSON, because the preview changes addresses in that.
async fn headers(headers: HeaderMap) -> Response {
    let all: BTreeMap<_, _> =
        headers.iter().map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned())).collect();
    let text = serde_json::to_string(&all).unwrap();
    let own = [(header::SET_COOKIE, "theirs=1; Domain=localhost"), (header::CONTENT_TYPE, "x/y")];
    (own, text).into_response()
}

/// One piece, and then nothing for as long as anybody waits.
async fn news() -> Response {
    let pieces = stream::iter([Ok::<_, std::io::Error>("data: 1\n\n")]).chain(stream::pending());
    ([(header::CONTENT_TYPE, "text/event-stream")], Body::from_stream(pieces)).into_response()
}
