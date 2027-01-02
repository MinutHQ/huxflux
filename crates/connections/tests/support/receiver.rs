//! A server of an outside agent that a hub calls.

use std::{
    collections::{BTreeSet, VecDeque},
    future::pending,
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header::LOCATION},
    response::IntoResponse,
};
use huxflux_access::Rights;
use huxflux_connections::{Names, NewCallback, Outbound, Proof, add_callback};
use huxflux_kernel::OutsideRequestId;
use huxflux_testkit::SecurePort;
use reqwest::Certificate;
use serde_json::Value;
use tokio::net::TcpListener;

use super::{World, rights};

/// Accepts the certificate of this port.
pub(crate) fn trusting(port: &SecurePort) -> Outbound {
    let certificate = Certificate::from_pem(port.certificate.as_bytes()).unwrap();
    Outbound::with(Arc::new(Here), vec![certificate]).unwrap()
}

pub(crate) struct Call {
    pub(crate) path: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Value,
    /// As it came.
    pub(crate) text: String,
}

#[derive(Clone, Default)]
struct Shared {
    calls: Arc<Mutex<Vec<Call>>>,
    status: Arc<Mutex<StatusCode>>,
    first: Arc<Mutex<VecDeque<StatusCode>>>,
    /// Calls below these paths never get an answer.
    stuck: Arc<Mutex<Option<String>>>,
}

pub(crate) struct Receiver {
    shared: Shared,
    url: String,
}

async fn hear(State(shared): State<Shared>, uri: Uri, headers: HeaderMap, body: String) -> impl IntoResponse {
    let (path, text) = (uri.path().to_owned(), body);
    let call = Call { path, headers, body: serde_json::from_str(&text).unwrap(), text };
    shared.calls.lock().unwrap().push(call);
    let is_stuck = shared.stuck.lock().unwrap().as_ref().is_some_and(|path| uri.path().contains(path));
    if is_stuck {
        pending::<()>().await;
    }
    let first = shared.first.lock().unwrap().pop_front();
    (first.unwrap_or(*shared.status.lock().unwrap()), [(LOCATION, "/elsewhere")])
}

/// Every name leads to this computer.
struct Here;

#[async_trait::async_trait]
impl Names for Here {
    async fn addresses(&self, _: &str) -> io::Result<Vec<IpAddr>> {
        Ok(vec![Ipv4Addr::LOCALHOST.into()])
    }
}

impl Receiver {
    /// With encryption, which this world trusts. The user has approved it.
    pub(crate) async fn secure(world: &mut World) -> Self {
        let port = SecurePort::open().await;
        world.outbound = trusting(&port);
        let (url, shared) = (format!("https://localhost:{}/hooks", port.port()), Shared::default());
        let app = Router::new().fallback(hear).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(port, app).await });
        let receiver = Self { shared, url };
        receiver.allow(world).await;
        receiver
    }

    /// The user has approved it.
    pub(crate) async fn new(world: &World) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hooks", listener.local_addr().unwrap());
        let shared = Shared::default();
        let app = Router::new().fallback(hear).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let receiver = Self { shared, url };
        receiver.allow(world).await;
        receiver
    }

    pub(crate) async fn allow(&self, world: &World) {
        let callbacks = BTreeSet::from([self.url.parse().unwrap()]);
        world.allow(Rights { callbacks, ..rights(world.machine) }).await;
    }

    pub(crate) async fn add(&self, world: &World, request: OutsideRequestId, id: &str) {
        let proof = Proof {
            token: Some("token".into()),
            scheme: Some("Bearer".into()),
            credentials: Some("secret".into()),
        };
        let new = NewCallback { id: Some(id.into()), url: self.address(id), proof };
        let me = world.me;
        world.run(move |tx| add_callback(tx, me, request, &new)).await.unwrap();
    }

    pub(crate) fn address(&self, id: &str) -> String {
        format!("{}/{id}", self.url)
    }

    pub(crate) fn answer(&self, status: u16) {
        *self.shared.status.lock().unwrap() = StatusCode::from_u16(status).unwrap();
    }

    /// Only to the next call.
    pub(crate) fn answer_once(&self, status: u16) {
        self.shared.first.lock().unwrap().push_back(StatusCode::from_u16(status).unwrap());
    }

    pub(crate) fn get_stuck(&self, path: Option<&str>) {
        *self.shared.stuck.lock().unwrap() = path.map(Into::into);
    }

    /// Calls that came to this path, answered or not.
    pub(crate) fn count(&self, path: &str) -> usize {
        self.shared.calls.lock().unwrap().iter().filter(|call| call.path.contains(path)).count()
    }

    /// Waits until so many calls to this path have come.
    pub(crate) async fn wait_for(&self, path: &str, count: usize) {
        let wait = async {
            while self.count(path) < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        // Less than the hub waits for an answer.
        tokio::time::timeout(Duration::from_secs(8), wait).await.unwrap();
    }

    /// Since the last time.
    pub(crate) fn calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut *self.shared.calls.lock().unwrap())
    }

    pub(crate) fn paths(&mut self) -> Vec<String> {
        self.calls().into_iter().map(|call| call.path).collect()
    }
}
