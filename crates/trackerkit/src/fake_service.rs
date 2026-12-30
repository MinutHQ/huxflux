use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use url::Url;

/// What a request gets in place of its answer.
#[derive(Clone, Debug)]
pub enum Fault {
    /// With this header, if it has a name.
    Status(u16, (&'static str, String)),
    /// It does what was asked, but nobody hears of it.
    Lost,
    /// It never answers.
    Silence,
    /// Something that isn't its own, such as the page of a network that wants a sign-in.
    Page,
    /// Exactly this.
    Answer(Answered),
}

#[derive(Clone, Debug)]
pub struct Asked {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub authorization: String,
    pub body: Value,
}

pub type Answered = (u16, Vec<(&'static str, String)>, Value);

struct Inner {
    answer: Box<dyn FnMut(&Asked) -> Answered + Send>,
    faults: VecDeque<Fault>,
    asked: Vec<Asked>,
}

/// A service on this computer. It counts requests and can fail like a real one.
#[derive(Clone)]
pub struct FakeService {
    pub address: Url,
    inner: Arc<Mutex<Inner>>,
}

impl FakeService {
    pub async fn start(answer: impl FnMut(&Asked) -> Answered + Send + 'static) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let inner = Inner { answer: Box::new(answer), faults: VecDeque::new(), asked: Vec::new() };
        let service = Self { address, inner: Arc::new(Mutex::new(inner)) };
        let app = Router::new().fallback(respond).with_state(service.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        service
    }

    /// The next requests fail, one for each.
    pub fn fail(&self, fault: Fault) {
        self.inner.lock().unwrap().faults.push_back(fault);
    }

    /// Since the last call.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut self.inner.lock().unwrap().asked)
    }
}

async fn respond(
    State(service): State<FakeService>,
    method: Method,
    uri: Uri,
    Query(query): Query<BTreeMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let authorization = headers.get("authorization").map(|value| value.to_str().unwrap().to_owned());
    let asked = Asked {
        method: method.to_string(),
        path: uri.path().to_owned(),
        query,
        authorization: authorization.unwrap_or_default(),
        body: serde_json::from_slice(&body).unwrap_or_default(),
    };
    let fault = {
        let mut inner = service.inner.lock().unwrap();
        inner.asked.push(asked.clone());
        inner.faults.pop_front()
    };
    match fault {
        Some(Fault::Silence) => std::future::pending().await,
        Some(Fault::Page) => (StatusCode::OK, "<html>Sign in</html>").into_response(),
        Some(Fault::Status(status, header)) => with_headers(status, vec![header], "{}".into()),
        Some(Fault::Answer((status, headers, body))) => with_headers(status, headers, body.to_string()),
        Some(Fault::Lost) => {
            (service.inner.lock().unwrap().answer)(&asked);
            with_headers(502, Vec::new(), String::new())
        }
        None => {
            let (status, headers, body) = (service.inner.lock().unwrap().answer)(&asked);
            with_headers(status, headers, body.to_string())
        }
    }
}

fn with_headers(status: u16, headers: Vec<(&'static str, String)>, body: String) -> Response {
    let mut response = (StatusCode::from_u16(status).unwrap(), body).into_response();
    for (name, value) in headers.into_iter().filter(|(name, _)| !name.is_empty()) {
        response.headers_mut().insert(name, value.parse().unwrap());
    }
    response
}
