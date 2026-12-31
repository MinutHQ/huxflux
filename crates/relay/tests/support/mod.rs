#![expect(clippy::indexing_slicing, reason = "a missing field gives null, and the test then fails")]

use std::{net::SocketAddr, time::Duration};

use futures_util::StreamExt;
use huxflux_kernel::Result;
use huxflux_relay::{Clock, Limits, Relay, SignIn, SignInSettings};
use huxflux_testkit::{Browser, IdentityProvider, RELAY_ID, RELAY_SECRET};
use huxflux_tunnel::{Session, Socket, dial, dial_as_hub, sign_in};
use reqwest::Client;
use tempfile::TempDir;
use tokio::{net::TcpListener, task::JoinHandle, time::timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use url::Url;

pub(crate) const SOON: Duration = Duration::from_secs(10);

pub(crate) const DEVICE: &str = "grant_type=urn:ietf:params:oauth:grant-type:device_code";

/// A relay that people sign in to, and that can be started again with what it saved.
pub(crate) struct World {
    pub(crate) http: Client,
    pub(crate) url: Url,
    pub(crate) provider: IdentityProvider,
    pub(crate) relay: Relay,
    pub(crate) clock: Clock,
    pub(crate) folder: TempDir,
    pub(crate) limits: Limits,
    address: SocketAddr,
    serving: (CancellationToken, JoinHandle<()>),
}

impl World {
    pub(crate) async fn start() -> Self {
        Self::with(Limits::default()).await
    }

    pub(crate) async fn with(limits: Limits) -> Self {
        let (provider, folder) = (IdentityProvider::start().await, TempDir::new().unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (address, clock) = (listener.local_addr().unwrap(), Clock::default());
        let url: Url = format!("http://{address}/").parse().unwrap();
        let settings = settings(&url, &provider, &folder, "example.com,guest@other.example", &clock);
        let relay = Relay::with_sign_in(limits.clone(), SignIn::open(settings).await.unwrap());
        let serving = serve(listener, &relay);
        let http = Client::builder().no_proxy().build().unwrap();
        Self { http, url, provider, relay, clock, folder, limits, address, serving }
    }

    /// Starts it again at the same address, with these people.
    pub(crate) async fn restart(&mut self, users: &str) {
        self.serving.0.cancel();
        timeout(SOON, &mut self.serving.1).await.unwrap().unwrap();
        let settings = settings(&self.url, &self.provider, &self.folder, users, &self.clock);
        self.relay = Relay::with_sign_in(self.limits.clone(), SignIn::open(settings).await.unwrap());
        self.serving = serve(TcpListener::bind(self.address).await.unwrap(), &self.relay);
    }

    pub(crate) fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    /// The page to open, and what the device waits with.
    pub(crate) async fn start_sign_in(&self) -> huxflux_tunnel::SignIn {
        sign_in(&self.http, &self.url, "laptop").await.unwrap()
    }

    /// Signs in one more device of this person, without waiting as a real device does. Returns its refresh token.
    pub(crate) async fn person(&self, id: &str, email: &str) -> String {
        self.provider.person(id, email);
        let (_, started) = self.post("device", "device_name=laptop").await;
        let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
        let page = Browser::default().sign_in(&text(&started["verification_uri_complete"])).await;
        assert_eq!(page.status, 200, "{}", page.text);
        let device = text(&started["device_code"]);
        text(&self.post("token", &format!("{DEVICE}&device_code={device}")).await.1["refresh_token"])
    }

    pub(crate) async fn session(&self, id: &str, email: &str) -> Session {
        let refresh = self.person(id, email).await;
        Session::new(self.http.clone(), self.url.clone(), refresh)
    }

    pub(crate) async fn hub(&self, token: &str, access: Option<&str>) -> Result<Socket> {
        dial_as_hub(&self.http, self.at("v1/hub").parse().unwrap(), token, access).await
    }

    pub(crate) async fn app(&self, hub: &str, access: Option<&str>) -> Result<Socket> {
        dial(&self.http, self.at(&format!("v1/connect/{hub}")).parse().unwrap(), access).await
    }

    pub(crate) async fn accept(&self, connection: &str) -> Socket {
        dial(&self.http, self.at(&format!("v1/accept/{connection}")).parse().unwrap(), None).await.unwrap()
    }

    /// The status and error of a request to a token endpoint.
    pub(crate) async fn post(&self, what: &str, form: &str) -> (u16, serde_json::Value) {
        let request = self.http.post(self.at(&format!("v1/oauth/{what}"))).body(form.to_owned());
        let request = request.header("content-type", "application/x-www-form-urlencoded");
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.json().await.unwrap_or_default())
    }
}

fn settings(
    url: &Url,
    provider: &IdentityProvider,
    folder: &TempDir,
    users: &str,
    clock: &Clock,
) -> SignInSettings {
    SignInSettings {
        url: url.clone(),
        issuer: provider.issuer.clone(),
        client_id: RELAY_ID.into(),
        client_secret: RELAY_SECRET.into(),
        users: users.parse().unwrap(),
        file: folder.path().join("relay.db"),
        clock: clock.clone(),
    }
}

fn serve(listener: TcpListener, relay: &Relay) -> (CancellationToken, JoinHandle<()>) {
    let (relay, stop) = (relay.clone(), CancellationToken::new());
    let stopped = stop.clone().cancelled_owned();
    (stop, tokio::spawn(async move { huxflux_relay::serve(listener, relay, stopped).await.unwrap() }))
}

/// The next text, or `None` once the connection has ended.
pub(crate) async fn next(socket: &mut Socket) -> Option<String> {
    loop {
        match timeout(SOON, socket.next()).await.unwrap() {
            Some(Ok(Message::Text(text))) => return Some(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

pub(crate) fn field(value: &serde_json::Value, name: &str) -> String {
    value.get(name).unwrap().as_str().unwrap().to_owned()
}
