//! The conversations that a harness has saved, also those that nobody started from here. It only reads them.

use std::path::{Path, PathBuf};

use huxflux_kernel::{Error, Result};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::{pin, select, sync::mpsc::Receiver};

use crate::{
    acp_connection::{Connection, Incoming},
    acp_messages::{UNKNOWN_METHOD, VERSION, initialize},
    harness_definition::Harness,
    harness_opening::{SESSION_LOST, START, Start},
    harness_retelling::{Retelling, Said},
};

/// Repeats a conversation without opening it, so a harness that is at work in it isn't disturbed. Not in ACP yet.
const READ: &str = "_session/read";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedConversation {
    pub session: String,
    /// Where the agent worked. It can be gone.
    pub folder: PathBuf,
    pub title: Option<String>,
    pub changed_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedConversations {
    /// In the order of the harness, which is usually the newest first.
    pub found: Vec<SavedConversation>,
    /// Asks for those that come after these.
    pub next: Option<String>,
}

/// A program of the harness that has no conversation. It ends when this is dropped.
pub struct Archive {
    title: String,
    connection: Connection,
    incoming: Receiver<Incoming>,
    lists: bool,
    read_with: Option<&'static str>,
}

impl Archive {
    /// `folder` is where the program runs. It says nothing about which conversations there are.
    pub async fn open(harness: &Harness, folder: &Path) -> Result<Self> {
        let start = Start { folder: folder.into(), ..Start::default() };
        let (connection, incoming) = Connection::open(harness, &start)?;
        let title = harness.title.clone();
        let mut archive = Self { title, connection, incoming, lists: false, read_with: None };
        let answer = archive.ask("initialize", initialize(), |_| {}).await?;
        if answer.get("protocolVersion").and_then(Value::as_u64) != Some(VERSION) {
            let text = format!("{} doesn't support version {VERSION} of ACP.", archive.title);
            return Err(Error::conflict("harness_too_new", text));
        }
        archive.lists = has(&answer, "/agentCapabilities/sessionCapabilities/list");
        archive.read_with = if has(&answer, "/agentCapabilities/_meta/sessionRead/supported")
            || has(&answer, "/_meta/sessionRead/supported")
        {
            Some(READ)
        } else {
            has(&answer, "/agentCapabilities/loadSession").then_some("session/load")
        };
        Ok(archive)
    }

    /// Of every folder. `after` is `next` of the ones before.
    pub async fn list(&mut self, after: Option<&str>) -> Result<SavedConversations> {
        if !self.lists || self.read_with.is_none() {
            return Err(self.not_supported());
        }
        let params = after.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        let answer = self.ask("session/list", params, |_| {}).await?;
        let found = answer.get("sessions").and_then(Value::as_array).into_iter().flatten();
        let next = answer.get("nextCursor").and_then(Value::as_str).map(ToOwned::to_owned);
        Ok(SavedConversations { found: found.filter_map(saved).collect(), next })
    }

    /// All of it, oldest first. Ends the program, because some can't let go of a conversation.
    pub async fn read(mut self, session: &str, folder: &Path) -> Result<Vec<Said>> {
        let Some(method) = self.read_with else { return Err(self.not_supported()) };
        let params = json!({ "sessionId": session, "cwd": folder, "mcpServers": [] });
        let mut retelling = Retelling::default();
        let heard = |mut params: Value| {
            // Others are of helpers, and their results are in this one.
            if params.get("sessionId").and_then(Value::as_str) == Some(session)
                && let Some(update) = params.get_mut("update")
            {
                retelling.read(update.take());
            }
        };
        self.ask(method, params, heard).await.map_err(|error| match error.code() {
            "harness_failed" => Error::conflict(SESSION_LOST, error.message()),
            _ => error,
        })?;
        Ok(retelling.finish())
    }

    fn not_supported(&self) -> Error {
        let text = format!("{} can't show the chats that it has saved.", self.title);
        Error::conflict("not_supported", text)
    }

    /// Everything that was sent before the answer is heard before this returns.
    async fn ask(&mut self, method: &str, params: Value, mut heard: impl FnMut(Value)) -> Result<Value> {
        let asking = self.connection.request_in_order(method, params, START);
        pin!(asking);
        loop {
            select! {
                answer = &mut asking => return answer,
                Some(message) = self.incoming.recv() => match message {
                    Incoming::Answered(caller, answer) => drop(caller.send(answer)),
                    Incoming::Notice { method, params } if method == "session/update" => heard(params),
                    Incoming::Request { id, .. } => {
                        self.connection.refuse(&id, UNKNOWN_METHOD, "Nobody is here to answer.").await?;
                    }
                    _ => {}
                },
            }
        }
    }
}

fn has(answer: &Value, path: &str) -> bool {
    answer.pointer(path).is_some_and(|value| !value.is_null() && value != &json!(false))
}

/// One without an ID or a folder can't be read.
fn saved(session: &Value) -> Option<SavedConversation> {
    let text = |name: &str| session.get(name)?.as_str().filter(|text| !text.trim().is_empty());
    let changed_at = text("updatedAt").and_then(|at| at.parse::<Timestamp>().ok());
    Some(SavedConversation {
        session: text("sessionId")?.to_owned(),
        folder: text("cwd")?.into(),
        title: text("title").map(|title| title.trim().to_owned()),
        changed_at_ms: changed_at.map(Timestamp::as_millisecond),
    })
}
