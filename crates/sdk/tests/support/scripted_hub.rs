use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use futures_util::stream;
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::watch};

use super::scripted_editing::Document;

/// Answers as a hub does, but does what the test says. Its events are numbered from 1.
#[derive(Clone)]
pub(crate) struct ScriptedHub {
    pub(crate) address: SocketAddr,
    hub: Arc<Hub>,
}

pub(super) struct Hub {
    pub(super) now: Mutex<Now>,
    newest: watch::Sender<usize>,
}

#[derive(Default)]
pub(crate) struct Now {
    /// What a stream sends, as it is.
    events: Vec<String>,
    /// Newest first.
    pub(crate) entries: Vec<Value>,
    pub(crate) list: Value,
    /// What the newest stream was asked for.
    followed: String,
    /// Refuses everything with this.
    pub(crate) refusal: Option<(u16, &'static str)>,
    /// Refuses the list with this.
    pub(crate) list_refusal: Option<(u16, &'static str)>,
    /// How long an answer needs after it was made.
    pub(crate) delay: Duration,
    /// How often each path was asked for.
    pub(crate) asked: HashMap<String, usize>,
    /// Commands that were carried out, in this order: key and path.
    pub(crate) done: Vec<(String, String)>,
    /// How often a command arrived.
    pub(crate) tried: usize,
    /// Carries out the next commands, but answers so many with an error of the server.
    pub(crate) lost_answers: usize,
    /// Commands to this path never get an answer.
    pub(crate) stuck: Option<String>,
    pub(crate) uploaded: Vec<u8>,
    pub(crate) file: Vec<u8>,
    pub(crate) document: Document,
}

pub(super) fn refused(status: u16, code: &str) -> Response {
    let status = StatusCode::from_u16(status).unwrap();
    (status, Json(json!({ "error": { "code": code, "message": "no" } }))).into_response()
}

impl ScriptedHub {
    pub(crate) async fn start() -> Self {
        let now = Now { list: json!([]), ..Now::default() };
        let hub = Arc::new(Hub { now: Mutex::new(now), newest: watch::Sender::new(0) });
        let router = Router::new()
            .route("/v1/remote", get(about))
            .route("/v1/events", get(events))
            .route("/v1/agents/a/transcript", get(transcript))
            .route("/v1/list", get(list))
            .route("/v1/uploads", post(start_upload))
            .route("/v1/uploads/{hash}", put(send_part))
            .route("/v1/files/{hash}", get(file))
            .route("/v1/do/{*what}", post(command))
            // Says what the page asked.
            .route("/v1/artifacts/a/data", post(async |asked: String| format!("{{\"result\":{asked}}}")))
            .merge(super::scripted_editing::routes())
            .layer(from_fn_with_state(Arc::clone(&hub), count))
            .with_state(Arc::clone(&hub));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, router).into_future());
        Self { address, hub }
    }

    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub(crate) fn now(&self) -> MutexGuard<'_, Now> {
        self.hub.now.lock().unwrap()
    }

    /// Changes something and sends an event about it, both at once.
    pub(crate) fn happen(&self, topic: &str, kind: &str, data: &Value, change: impl FnOnce(&mut Now)) {
        let mut now = self.now();
        change(&mut now);
        let seq = now.events.len() + 1;
        let event = json!({ "seq": seq, "topic": topic, "type": kind, "at_ms": 0, "data": data });
        now.events.push(format!("id: {seq}\nevent: {kind}\ndata: {event}\n\n"));
        self.hub.newest.send_replace(seq);
    }

    /// Sends something that isn't an event.
    pub(crate) fn say(&self, text: &str) {
        let mut now = self.now();
        now.events.push(text.into());
        self.hub.newest.send_replace(now.events.len());
    }

    /// As after the hub's data was restored from a backup.
    pub(crate) fn go_back_to(&self, seq: usize) {
        self.now().events.truncate(seq);
        self.hub.newest.send_replace(seq);
    }

    pub(crate) fn add(&self, id: &str, text: &str) {
        let position = self.now().entries.len() + 1;
        let entry =
            json!({ "id": id, "position": position, "content": { "type": "agent_text", "text": text } });
        self.happen("agent:a", "entry.added", &entry, |now| now.entries.insert(0, entry.clone()));
    }

    pub(crate) fn write(&self, id: &str, more: &str) {
        self.happen("agent:a", "entry.text", &json!({ "id": id, "text": more }), |now| {
            let entry = now.entries.iter_mut().find(|entry| entry["id"] == id).unwrap();
            let text = entry["content"]["text"].as_str().unwrap().to_owned() + more;
            entry["content"]["text"] = text.into();
        });
    }

    pub(crate) fn set_list(&self, list: Value) {
        self.happen("things", "thing.changed", &json!({}), |now| now.list = list);
    }

    pub(crate) fn entries(&self) -> Vec<Value> {
        self.now().entries.clone()
    }

    pub(crate) fn followed(&self) -> String {
        self.now().followed.clone()
    }

    pub(crate) fn asked(&self, path: &str) -> usize {
        self.now().asked.get(path).copied().unwrap_or_default()
    }
}

async fn count(State(hub): State<Arc<Hub>>, request: Request, next: Next) -> Response {
    let is_stream = ["/v1/events", "/v1/artifacts/a/editing"].contains(&request.uri().path());
    let refusal = {
        let mut now = hub.now.lock().unwrap();
        *now.asked.entry(request.uri().path().to_owned()).or_default() += 1;
        if request.uri().path() == "/v1/events" {
            now.followed = request.uri().query().unwrap_or_default().into();
        }
        now.refusal
    };
    if let Some((status, code)) = refusal {
        return refused(status, code);
    }
    let answer = next.run(request).await;
    let delay = hub.now.lock().unwrap().delay;
    if !is_stream {
        tokio::time::sleep(delay).await;
    }
    answer
}

async fn about(State(hub): State<Arc<Hub>>) -> Json<Value> {
    Json(json!({ "seq": hub.now.lock().unwrap().events.len(), "data": {} }))
}

/// As the real one: what was missed, then what is new, and a sign of life in between.
async fn events(State(hub): State<Arc<Hub>>, Query(query): Query<HashMap<String, String>>) -> Response {
    let after: usize = query["after"].parse().unwrap();
    let newest = hub.newest.subscribe();
    let stream = stream::unfold((hub, newest, after), |(hub, mut newest, after)| async move {
        let life = tokio::time::timeout(Duration::from_millis(100), newest.wait_for(|seq| *seq != after));
        if life.await.is_err() {
            return Some((Ok::<_, Infallible>(Bytes::from_static(b": \n\n")), (hub, newest, after)));
        }
        let (text, last) = {
            let now = hub.now.lock().unwrap();
            if now.events.len() < after {
                return None;
            }
            (now.events[after..].concat(), now.events.len())
        };
        Some((Ok(Bytes::from(text)), (hub, newest, last)))
    });
    Response::new(Body::from_stream(stream))
}

async fn transcript(
    State(hub): State<Arc<Hub>>,
    Query(query): Query<HashMap<String, String>>,
) -> Json<Value> {
    let (limit, now) = (query["limit"].parse().unwrap(), hub.now.lock().unwrap());
    let before = query.get("before").map_or(u64::MAX, |before| before.parse().unwrap());
    let older = |entry: &&Value| entry["position"].as_u64().unwrap() < before;
    let entries: Vec<_> = now.entries.iter().filter(older).take(limit).collect();
    Json(json!({ "seq": now.events.len(), "data": entries }))
}

async fn list(State(hub): State<Arc<Hub>>) -> Response {
    let now = hub.now.lock().unwrap();
    match now.list_refusal {
        Some((status, code)) => refused(status, code),
        None => Json(json!({ "seq": now.events.len(), "data": now.list })).into_response(),
    }
}

async fn command(
    State(hub): State<Arc<Hub>>,
    method: Method,
    Path(what): Path<String>,
    headers: HeaderMap,
) -> Response {
    assert_eq!(method, Method::POST);
    let key = headers["idempotency-key"].to_str().unwrap().to_owned();
    let (is_stuck, is_lost) = {
        let mut now = hub.now.lock().unwrap();
        now.tried += 1;
        if what == "refused" {
            return refused(409, "not_now");
        }
        if !now.done.iter().any(|(known, _)| *known == key) {
            now.done.push((key, what.clone()));
        }
        let is_lost = now.lost_answers > 0;
        now.lost_answers = now.lost_answers.saturating_sub(1);
        (now.stuck.as_ref() == Some(&what), is_lost)
    };
    if is_stuck {
        std::future::pending::<()>().await;
    }
    if is_lost {
        return refused(502, "bad_gateway");
    }
    Json(json!({ "did": what })).into_response()
}

fn upload(now: &Now, size: usize) -> Value {
    json!({ "received": now.uploaded.len(), "present": now.uploaded.len() == size })
}

async fn start_upload(State(hub): State<Arc<Hub>>, Json(new): Json<Value>) -> Json<Value> {
    let size = usize::try_from(new["files"][0]["size"].as_u64().unwrap()).unwrap();
    Json(json!({ "files": [upload(&hub.now.lock().unwrap(), size)], "max_part": 100_000 }))
}

async fn send_part(State(hub): State<Arc<Hub>>, headers: HeaderMap, part: Bytes) -> Response {
    let range = headers["content-range"].to_str().unwrap().strip_prefix("bytes ").unwrap().to_owned();
    let (place, size) = range.split_once('/').unwrap();
    let from: usize = place.split_once('-').unwrap().0.parse().unwrap();
    let mut now = hub.now.lock().unwrap();
    if from != now.uploaded.len() {
        return refused(409, "wrong_part");
    }
    now.uploaded.extend_from_slice(&part);
    Json(upload(&now, size.parse().unwrap())).into_response()
}

async fn file(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    let content = hub.now.lock().unwrap().file.clone();
    let Some(range) = headers.get("range") else { return content.into_response() };
    let from = range.to_str().unwrap().strip_prefix("bytes=").unwrap().strip_suffix('-').unwrap();
    let from: usize = from.parse().unwrap();
    if from >= content.len() {
        return refused(416, "range");
    }
    (StatusCode::PARTIAL_CONTENT, content[from..].to_vec()).into_response()
}
