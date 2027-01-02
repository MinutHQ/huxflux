//! What is asked for, and which events change the answer.

use serde::Deserialize;
use serde_json::Value;

use crate::{
    sdk_events::Event,
    sdk_problem::{Failure, Problem},
    sdk_ways::{Ask, Ways},
};

/// How many entries of a chat are loaded at once.
pub(crate) const PAGE: usize = 50;
/// After these, a chat can have other entries than before.
const NEW_ENTRIES: [&str; 2] = ["agent.moved", "agent.version_changed"];

/// It comes often, and has all that changes in a list of agents.
pub(crate) const DOING: &str = "agent.doing_changed";

const PINNED: &str = "entry.pinned";

pub(crate) struct Request {
    pub(crate) path: String,
    /// Of events that can change it, or their kinds.
    topics: Vec<String>,
    /// The topic of the agent, if this is its transcript.
    pub(crate) chat: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Snapshot {
    pub(crate) seq: u64,
    pub(crate) data: Value,
}

fn chat_of(path: &str) -> Option<String> {
    let id = path.strip_prefix("/v1/agents/")?.strip_suffix("/transcript")?;
    (!id.contains('/')).then(|| format!("agent:{id}"))
}

impl Request {
    pub(crate) fn new(path: String, topics: Vec<String>) -> Self {
        let chat = chat_of(&path);
        Self { path, topics, chat }
    }

    pub(crate) fn topics(&self) -> impl Iterator<Item = &String> {
        self.chat.iter().chain(&self.topics)
    }

    pub(crate) fn is_changed_by(&self, event: &Event) -> bool {
        if let Some(chat) = &self.chat {
            return event.topic == *chat;
        }
        let about = event.topic.split(':').next().unwrap_or_default();
        let names = [&*event.topic, about, &*event.kind];
        // Agents write all the time. What the user pinned is a list of its own, and seldom changes.
        let is_writing = event.kind.starts_with("entry.") && event.kind != PINNED;
        !is_writing && self.topics.iter().any(|topic| names.contains(&&**topic))
    }

    /// Whether the event itself doesn't say how.
    pub(crate) fn is_loaded_after(&self, event: &Event) -> bool {
        if self.chat.is_none() { event.kind != DOING } else { NEW_ENTRIES.contains(&&*event.kind) }
    }

    pub(crate) async fn fetch(&self, ways: &Ways, wanted: usize) -> Result<Snapshot, Failure> {
        if self.chat.is_none() {
            return ask(ways, self.path.clone()).await;
        }
        let Snapshot { seq, data: mut all } = ask(ways, self.page(None)).await?;
        // As much as the user had before, so that nothing jumps.
        while let Value::Array(entries) = &mut all
            && entries.len() < wanted
            && entries.len().is_multiple_of(PAGE)
            && let Some(position) = entries.last().and_then(position)
        {
            let Value::Array(older) = ask(ways, self.page(Some(position))).await?.data else { break };
            if older.is_empty() {
                break;
            }
            entries.extend(older);
        }
        Ok(Snapshot { seq, data: all })
    }

    pub(crate) fn page(&self, before: Option<u64>) -> String {
        let before = before.map(|position| format!("&before={position}")).unwrap_or_default();
        format!("{}?limit={PAGE}{before}", self.path)
    }
}

pub(crate) fn position(entry: &Value) -> Option<u64> {
    entry.get("position")?.as_u64()
}

pub(crate) async fn ask(ways: &Ways, path: String) -> Result<Snapshot, Failure> {
    let answer = ways.ask(Ask::get(path)).await?;
    let Ok(snapshot) = serde_json::from_slice(&answer) else {
        let problem = Problem::new("not_followable", "This request can't be followed. Ask for it once.");
        return Err(Failure::Refused(reqwest::StatusCode::OK, problem));
    };
    Ok(snapshot)
}
