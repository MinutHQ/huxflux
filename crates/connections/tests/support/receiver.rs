//! A server of an outside agent that a hub calls.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header::LOCATION},
    response::IntoResponse,
};
use huxflux_access::Rights;
use huxflux_connections::{NewCallback, Proof, add_callback};
use huxflux_kernel::OutsideRequestId;
use serde_json::Value;
use tokio::net::TcpListener;

use super::{World, rights};

pub(crate) struct Call {
    pub(crate) path: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Value,
}

#[derive(Clone, Default)]
struct Shared {
    calls: Arc<Mutex<Vec<Call>>>,
    status: Arc<Mutex<StatusCode>>,
}

pub(crate) struct Receiver {
    shared: Shared,
    url: String,
}

async fn hear(State(shared): State<Shared>, uri: Uri, headers: HeaderMap, body: String) -> impl IntoResponse {
    let call = Call { path: uri.path().into(), headers, body: serde_json::from_str(&body).unwrap() };
    shared.calls.lock().unwrap().push(call);
    (*shared.status.lock().unwrap(), [(LOCATION, "/elsewhere")])
}

impl Receiver {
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

    /// Since the last time.
    pub(crate) fn calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut *self.shared.calls.lock().unwrap())
    }

    pub(crate) fn paths(&mut self) -> Vec<String> {
        self.calls().into_iter().map(|call| call.path).collect()
    }
}
