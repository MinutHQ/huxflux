use std::{collections::HashMap, convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{StreamExt, stream::unfold};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::scripted_hub::{Hub, refused};

/// One document, in which everybody who doesn't say who they are is a new editor.
pub(crate) struct Document {
    pub(crate) id: &'static str,
    editors: u32,
    /// The editors of the streams that are open.
    pub(crate) connected: Vec<String>,
    /// What each stream was asked for.
    pub(crate) opened: Vec<HashMap<String, String>>,
    /// What arrived, and from whom.
    pub(crate) changes: Vec<(String, String)>,
    pub(crate) cursors: usize,
    /// Refuses the next change with this.
    pub(crate) refusal: Option<(u16, &'static str)>,
    pub(crate) is_gone: bool,
    /// Ends all streams.
    ends: watch::Sender<u32>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            id: "doc",
            editors: 0,
            connected: Vec::new(),
            opened: Vec::new(),
            changes: Vec::new(),
            cursors: 0,
            refusal: None,
            is_gone: false,
            ends: watch::Sender::new(0),
        }
    }
}

impl Document {
    pub(crate) fn end_streams(&self) {
        self.ends.send_modify(|ends| *ends += 1);
    }
}

pub(super) fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/v1/artifacts/a/editing", get(open))
        .route("/v1/artifacts/a/editing/changes", post(change))
        .route("/v1/artifacts/a/editing/cursor", post(point))
        .route("/v1/artifacts/a/versions/3", get(version))
        .route("/v1/files/of-a", get(async || "abc"))
}

/// Takes the editor off the list when its stream ends.
struct Seat(Arc<Hub>, String);

impl Drop for Seat {
    fn drop(&mut self) {
        let Self(hub, editor) = self;
        let connected = &mut hub.now.lock().unwrap().document.connected;
        let at = connected.iter().position(|one| one == editor).unwrap();
        connected.remove(at);
    }
}

async fn open(State(hub): State<Arc<Hub>>, Query(query): Query<HashMap<String, String>>) -> Response {
    let (editor, id, ends) = {
        let document = &mut hub.now.lock().unwrap().document;
        if document.is_gone {
            return refused(404, "artifact_not_found");
        }
        document.opened.push(query.clone());
        let known = query.get("editor").filter(|_| query.get("document").is_some_and(|id| id == document.id));
        let editor = known.cloned().unwrap_or_else(|| {
            document.editors += 1;
            document.editors.to_string()
        });
        document.connected.push(editor.clone());
        (editor, document.id, document.ends.subscribe())
    };
    let first = json!({ "document": id, "editor": editor, "text": "größer", "version": 3 });
    let first = Bytes::from(format!("event: open\ndata: {first}\n\n"));
    let rest = unfold((Seat(hub, editor), ends), |(seat, mut ends)| async move {
        let end = tokio::time::timeout(Duration::from_millis(100), ends.changed()).await;
        let news = Bytes::from_static(b"event: news\ndata: {\"type\":\"people\"}\n\n");
        end.is_err().then_some((news, (seat, ends)))
    });
    let all = futures_util::stream::iter([first]).chain(rest).map(Ok::<_, Infallible>);
    Response::new(Body::from_stream(all))
}

async fn change(State(hub): State<Arc<Hub>>, Json(change): Json<Value>) -> Response {
    let document = &mut hub.now.lock().unwrap().document;
    let editor = change["editor"].as_str().unwrap().to_owned();
    if let Some((status, code)) = document.refusal.take() {
        return refused(status, code);
    }
    if change["document"] != document.id || !document.connected.contains(&editor) {
        return refused(409, "not_open");
    }
    document.changes.push((editor, change["changes"].as_str().unwrap().to_owned()));
    StatusCode::NO_CONTENT.into_response()
}

async fn point(State(hub): State<Arc<Hub>>) -> StatusCode {
    hub.now.lock().unwrap().document.cursors += 1;
    StatusCode::NO_CONTENT
}

async fn version() -> Json<Value> {
    let file = |path: &str, kind: &str, size: u32| json!({ "path": path, "type": kind, "sha256": "of-a", "size": size });
    let files = [
        file("a.png", "image/png", 3),
        file("a.js", "text/javascript", 3),
        file("big.png", "image/png", 20_000_000),
    ];
    Json(json!({ "entry": "index.html", "files": files }))
}
