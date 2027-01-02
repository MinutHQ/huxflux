//! Connects the editor of an artifact, which is a page in the app, with the hub.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use hyper::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::{
        Mutex as Turn,
        mpsc::{Receiver, Sender, channel},
    },
    time::sleep,
};
use tokio_util::task::AbortOnDropHandle;
use url::form_urlencoded;

use crate::{
    sdk_drafts::{Drafts, Unsent},
    sdk_events::{Frame, Reader},
    sdk_http::{Content, next_piece},
    sdk_hub::Hub,
    sdk_page_files::PageFiles,
    sdk_problem::{Failure, Problem, Result},
    sdk_timing::Timing,
    sdk_ways::{Ask, Way, Ways},
};

/// What the editor calls a lost connection.
const NO_CONNECTION: &str = "no_connection";
/// Messages that the app hasn't asked for. After these, the hub has to wait too.
const MOST_WAITING: usize = 256;

/// Carries messages between one open editor and the hub. The editor leaves when this is dropped.
pub struct Editing {
    hub: Hub,
    artifact: String,
    /// Ready messages for the editor.
    told: Turn<Receiver<String>>,
    teller: Sender<String>,
    /// Ends the one before.
    stream: Mutex<Option<AbortOnDropHandle<()>>>,
    /// The key of what is kept for this editor.
    kept: Mutex<Option<String>>,
    /// The newest one that the document has.
    version: Arc<AtomicU32>,
    files: Arc<PageFiles>,
}

/// What an editor says and this is about. The app reads the others.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Said {
    Connect {
        #[serde(default)]
        query: BTreeMap<String, String>,
    },
    Send {
        id: u64,
        to: Target,
        body: Value,
    },
    Keep {
        unsent: Option<Unsent>,
    },
    /// A page needs one of its own files.
    Load {
        path: String,
    },
    /// The app has these words now.
    Kept,
    Closed,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Target {
    Changes,
    Cursor,
}

/// The first thing that the hub says.
#[derive(Deserialize)]
pub(crate) struct Opened {
    pub(crate) document: String,
    pub(crate) editor: String,
    #[serde(default)]
    version: u32,
    /// All of it, for the editor.
    #[serde(skip)]
    text: String,
}

/// The only news that matters here. Its name is the one that the hub uses.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Saved {
    Saved { version: u32 },
}

pub(crate) struct Stream {
    body: Content,
    reader: Reader,
    waiting: std::vec::IntoIter<Frame>,
    timing: Timing,
}

pub(crate) fn editing_path(artifact: &str) -> String {
    format!("/v1/artifacts/{artifact}/editing")
}

impl Hub {
    /// For an open editor of this artifact. Use one for each.
    pub fn edit(&self, artifact: &str) -> Editing {
        let (teller, told) = channel(MOST_WAITING);
        Editing {
            hub: self.clone(),
            artifact: artifact.to_owned(),
            told: Turn::new(told),
            teller,
            stream: Mutex::default(),
            kept: Mutex::default(),
            version: Arc::default(),
            files: Arc::default(),
        }
    }
}

impl Stream {
    pub(crate) async fn open<'a>(
        ways: &Ways,
        way: Way,
        artifact: &str,
        query: impl IntoIterator<Item = (&'a str, &'a String)>,
        timing: Timing,
    ) -> Result<(Self, Opened), Failure> {
        let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();
        let ask = Ask::get(format!("{}?{query}", editing_path(artifact)));
        let body = ways.start_over(way, ask).await?.into_body();
        let mut stream = Self { body, reader: Reader::default(), waiting: Vec::new().into_iter(), timing };
        let unclear = || Failure::NoAnswer(Problem::unavailable("Something else answers there."));
        let first = stream.next().await?.ok_or_else(unclear)?;
        let mut opened: Opened = serde_json::from_str(&first.data).map_err(|_| unclear())?;
        opened.text = first.data;
        Ok((stream, opened))
    }

    /// `None` at the end, or if it can't be read.
    async fn next(&mut self) -> Result<Option<Frame>, Failure> {
        loop {
            if let Some(frame) = self.waiting.next() {
                return Ok(Some(frame));
            }
            let Some(piece) = next_piece(&mut self.body, self.timing.silence).await? else { return Ok(None) };
            let Ok(frames) = self.reader.frames(&piece) else { return Ok(None) };
            self.waiting = frames.into_iter();
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Editing {
    /// Give it each message of the editor, as JSON. It doesn't wait.
    pub fn hear(&self, message: &str) {
        let said = match serde_json::from_str(message) {
            Ok(said) => said,
            Err(error) => return tracing::warn!("the editor said something strange: {error}"),
        };
        match said {
            Said::Connect { query } => self.connect(query),
            Said::Send { id, to, body } => self.send(id, to, &body),
            Said::Keep { unsent } => self.keep(unsent),
            Said::Load { path } => self.load(path),
            Said::Kept => self.keep(None),
            Said::Closed => *lock(&self.stream) = None,
            Said::Other => {}
        }
    }

    /// Waits for the next message for the editor, as JSON.
    pub async fn next(&self) -> Result<String> {
        let told = self.told.lock().await.recv().await;
        told.ok_or_else(|| Problem::new("closed", "This editor was closed."))
    }

    fn connect(&self, query: BTreeMap<String, String>) {
        let mut stream = lock(&self.stream);
        // First, so that nothing of the former one comes after something of the new one.
        *stream = None;
        let line = Line {
            ways: Arc::clone(&self.hub.core.ways),
            drafts: Arc::clone(&self.hub.core.drafts),
            artifact: self.artifact.clone(),
            query,
            teller: self.teller.clone(),
            version: Arc::clone(&self.version),
            timing: self.hub.sdk.timing,
        };
        *stream = Some(self.hub.sdk.work.start(async move {
            let code = line.keep().await;
            line.tell(&json!({ "type": "offline", "code": code }).to_string()).await;
        }));
    }

    /// It arrives even if the editor is closed now.
    fn send(&self, id: u64, to: Target, body: &Value) {
        let to = match to {
            Target::Changes => "changes",
            Target::Cursor => "cursor",
        };
        let ask = Ask::json(Method::POST, format!("{}/{to}", editing_path(&self.artifact)), body);
        let (ways, teller) = (Arc::clone(&self.hub.core.ways), self.teller.clone());
        self.hub.sdk.work.let_go(async move {
            let code = ways.ask(ask).await.err().map(answer_code);
            let answer = json!({ "type": "answer", "id": id, "code": code });
            drop(teller.send(answer.to_string()).await);
        });
    }

    fn load(&self, path: String) {
        let (ways, files) = (Arc::clone(&self.hub.core.ways), Arc::clone(&self.files));
        let (artifact, teller) = (self.artifact.clone(), self.teller.clone());
        let version = self.version.load(Ordering::Relaxed);
        self.hub.sdk.work.let_go(async move {
            let url = files.load(&ways, &artifact, version, &path).await;
            let loaded = json!({ "type": "loaded", "path": path, "url": url });
            drop(teller.send(loaded.to_string()).await);
        });
    }

    fn keep(&self, unsent: Option<Unsent>) {
        let drafts = Arc::clone(&self.hub.core.drafts);
        let mut kept = lock(&self.kept);
        if let Some(unsent) = unsent {
            let key = unsent.key();
            if let Some(before) = kept.replace(key.clone()).filter(|before| *before != key) {
                drafts.let_go(&before);
            }
            drafts.keep(&self.artifact, unsent);
        } else if let Some(key) = &*kept {
            drafts.drop_kept(key);
        } else {
            return;
        }
        self.hub.sdk.work.let_go(async move { drafts.save().await });
    }
}

impl Drop for Editing {
    fn drop(&mut self) {
        if let Some(key) = lock(&self.kept).take() {
            self.hub.core.drafts.let_go(&key);
        }
    }
}

/// The editor tries again after the first three, and the SDK after a lost connection.
fn answer_code(failure: Failure) -> String {
    match failure {
        Failure::Refused(StatusCode::TOO_MANY_REQUESTS, _) => "too_fast".into(),
        Failure::Refused(status, _) if status.is_server_error() => "internal".into(),
        Failure::NoAnswer(_) | Failure::Refused(StatusCode::UNAUTHORIZED, _) => NO_CONNECTION.into(),
        Failure::Refused(_, problem) => problem.code,
    }
}

/// One connection of an editor.
struct Line {
    ways: Arc<Ways>,
    drafts: Arc<Drafts>,
    artifact: String,
    query: BTreeMap<String, String>,
    teller: Sender<String>,
    version: Arc<AtomicU32>,
    timing: Timing,
}

impl Line {
    async fn tell(&self, message: &str) {
        drop(self.teller.send(message.to_owned()).await);
    }

    /// Connects as soon as it is possible, and returns why it ended.
    async fn keep(&self) -> String {
        let mut failures = 0;
        loop {
            let Some(way) = self.ways.opened().await else { return NO_CONNECTION.into() };
            // First, so that the editor begins with what an earlier one wrote.
            self.drafts.send_left(way, Some(&self.artifact)).await;
            let query = self.query.iter().map(|(name, value)| (&**name, value));
            match Stream::open(&self.ways, way, &self.artifact, query, self.timing).await {
                Ok((stream, opened)) => {
                    tokio::select! {
                        () = self.pass_on(stream, &opened) => {}
                        () = self.ways.left(way) => {}
                    }
                    return NO_CONNECTION.into();
                }
                Err(failure) => {
                    let code = answer_code(failure);
                    if ![NO_CONNECTION, "internal", "too_fast"].contains(&&*code) {
                        return code;
                    }
                }
            }
            sleep(self.timing.wait_after(failures)).await;
            failures += 1;
        }
    }

    async fn pass_on(&self, mut stream: Stream, opened: &Opened) {
        self.version.store(opened.version, Ordering::Relaxed);
        self.tell(&format!(r#"{{"type":"open","data":{}}}"#, opened.text)).await;
        while let Ok(Some(frame)) = stream.next().await {
            if frame.kind == "news" {
                if let Ok(Saved::Saved { version }) = serde_json::from_str(&frame.data) {
                    self.version.store(version, Ordering::Relaxed);
                }
                self.tell(&format!(r#"{{"type":"news","data":{}}}"#, frame.data)).await;
            }
        }
    }
}
