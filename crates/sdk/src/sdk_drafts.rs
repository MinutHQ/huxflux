//! What people wrote without a connection. It is kept on the device until the hub has it, also without an editor.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use hyper::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{
    sync::{Mutex as Turn, Notify},
    time::sleep,
};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    sdk_copies::Sealed,
    sdk_editing::{Stream, editing_path},
    sdk_problem::{Failure, Problem, Result},
    sdk_timing::{Timing, now_ms},
    sdk_ways::{Ask, Way, Ways},
    sdk_work::Work,
};

const FILE: &str = "edits";
/// Changes that make the hub fail each time aren't sent forever.
const MOST_ERRORS: u32 = 10;
/// What can't be sent, and no app has asked about.
const FORGOTTEN_AFTER: Duration = Duration::from_hours(30 * 24);

/// What an editor asks to keep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Unsent {
    document: String,
    editor: String,
    changes: String,
    #[serde(default)]
    words: String,
}

/// What the user wrote in an artifact, and the hub doesn't have yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsentEdit {
    pub key: String,
    pub artifact: String,
    /// The new words, to offer them if they can't be sent any more.
    pub words: String,
    pub made_at_ms: i64,
    /// Why it won't be sent. It stays in the list until the app forgets it.
    pub problem: Option<Problem>,
    unsent: Unsent,
    #[serde(skip)]
    errors: u32,
}

#[derive(Default)]
struct Edits {
    all: Vec<UnsentEdit>,
    /// Their editors are open, and send them.
    held: HashSet<String>,
}

pub(crate) struct Drafts {
    edits: Mutex<Edits>,
    /// Locked while it writes, so that writes come one after the other, and the last has everything.
    has_ended: Turn<bool>,
    /// Each is sent by one only.
    sending: Turn<()>,
    left: Notify,
    files: Sealed,
    ways: Arc<Ways>,
    timing: Timing,
}

fn began_again() -> Problem {
    Problem::new(
        "document_began_again",
        "This was written for a document that the hub doesn't have any more.",
    )
}

impl Unsent {
    /// The same for the same editor.
    pub(crate) fn key(&self) -> String {
        format!("{}-{}", self.document, self.editor)
    }
}

impl Drafts {
    pub(crate) async fn open(files: Sealed, ways: Arc<Ways>, timing: Timing) -> Arc<Self> {
        let saved = files.read(FILE.into()).await;
        let mut all: Vec<UnsentEdit> =
            saved.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let oldest = now_ms() - i64::try_from(FORGOTTEN_AFTER.as_millis()).unwrap_or(i64::MAX);
        all.retain(|edit| edit.problem.is_none() || edit.made_at_ms > oldest);
        Arc::new(Self {
            edits: Mutex::new(Edits { all, ..Edits::default() }),
            has_ended: Turn::default(),
            sending: Turn::default(),
            left: Notify::new(),
            files,
            ways,
            timing,
        })
    }

    fn edits(&self) -> MutexGuard<'_, Edits> {
        self.edits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn all(&self) -> Vec<UnsentEdit> {
        self.edits().all.clone()
    }

    /// For an editor that is open. It replaces what was kept for it before.
    pub(crate) fn keep(&self, artifact: &str, unsent: Unsent) {
        let key = unsent.key();
        let mut edits = self.edits();
        edits.held.insert(key.clone());
        let made_at_ms = now_ms();
        let words = unsent.words.clone();
        let artifact = artifact.to_owned();
        let new =
            UnsentEdit { key: key.clone(), artifact, words, made_at_ms, problem: None, unsent, errors: 0 };
        match edits.all.iter_mut().find(|edit| edit.key == key) {
            Some(known) => *known = UnsentEdit { made_at_ms: known.made_at_ms, ..new },
            None => edits.all.push(new),
        }
    }

    pub(crate) fn drop_kept(&self, key: &str) {
        self.edits().all.retain(|edit| edit.key != key);
    }

    /// Its editor is closed.
    pub(crate) fn let_go(&self, key: &str) {
        self.edits().held.remove(key);
        self.left.notify_one();
    }

    pub(crate) async fn save(&self) {
        let has_ended = self.has_ended.lock().await;
        if *has_ended {
            return;
        }
        let Ok(text) = serde_json::to_vec(&self.all()) else { return };
        if let Err(problem) = self.files.write(FILE.into(), text).await {
            tracing::warn!("what was written may be lost if the app ends now: {problem}");
        }
    }

    pub(crate) async fn forget(&self, key: &str) {
        self.drop_kept(key);
        self.save().await;
    }

    /// Sends and writes nothing more. What is saved stays.
    pub(crate) async fn end(&self) {
        *self.has_ended.lock().await = true;
        *self.edits() = Edits::default();
    }

    /// Sends what was left, as soon as there is a connection.
    pub(crate) fn start(self: &Arc<Self>, work: &Work) -> AbortOnDropHandle<()> {
        let this = Arc::clone(self);
        work.keep(
            move || {
                let this = Arc::clone(&this);
                async move { this.run().await }
            },
            |_| {},
        )
    }

    async fn run(&self) {
        let mut failures = 0;
        loop {
            if self.next(None).is_none() {
                self.left.notified().await;
                continue;
            }
            let Some(way) = self.ways.opened().await else { return };
            if self.send_left(way, None).await {
                failures = 0;
            } else {
                sleep(self.timing.wait_after(failures)).await;
                failures += 1;
            }
        }
    }

    /// One that nobody else sends.
    fn next(&self, artifact: Option<&str>) -> Option<UnsentEdit> {
        let edits = self.edits();
        let is_left = |edit: &&UnsentEdit| {
            edit.problem.is_none()
                && !edits.held.contains(&edit.key)
                && artifact.is_none_or(|artifact| edit.artifact == artifact)
        };
        edits.all.iter().find(is_left).cloned()
    }

    /// Returns whether nothing is left.
    pub(crate) async fn send_left(&self, way: Way, artifact: Option<&str>) -> bool {
        let _sending = self.sending.lock().await;
        while let Some(edit) = self.next(artifact) {
            match self.send(way, &edit).await {
                Ok(()) => self.forget(&edit.key).await,
                Err(failure) => {
                    let is_final = self.failed(&edit.key, failure);
                    self.save().await;
                    if !is_final {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Returns whether it is given up.
    fn failed(&self, key: &str, failure: Failure) -> bool {
        let can_pass = match &failure {
            // The connection finds out what the user has to do. The stream that it needs can end at any time.
            Failure::Refused(status, problem) => {
                *status == StatusCode::UNAUTHORIZED
                    || ["not_paired", "not_open"].contains(&&*problem.code)
                    || failure.can_pass()
            }
            Failure::NoAnswer(_) => true,
        };
        let mut edits = self.edits();
        let Some(edit) = edits.all.iter_mut().find(|edit| edit.key == key) else { return true };
        edit.errors += u32::from(matches!(&failure, Failure::Refused(status, _) if status.is_server_error()));
        if !can_pass || edit.errors >= MOST_ERRORS {
            edit.problem = Some(failure.into());
        }
        edit.problem.is_some()
    }

    async fn send(&self, way: Way, edit: &UnsentEdit) -> Result<(), Failure> {
        let Unsent { document, editor, changes, .. } = &edit.unsent;
        let query = [("document", document), ("editor", editor)];
        // Only who is connected as this editor can send its changes.
        let (_stream, opened) = Stream::open(&self.ways, way, &edit.artifact, query, self.timing).await?;
        if opened.document != *document || opened.editor != *editor {
            return Err(Failure::Refused(StatusCode::GONE, began_again()));
        }
        let body = json!({ "document": document, "editor": editor, "changes": changes });
        let path = format!("{}/changes", editing_path(&edit.artifact));
        self.ways.ask_over(way, Ask::json(Method::POST, path, &body)).await.map(drop)
    }
}
