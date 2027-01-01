//! What goes to a bot over A2A 1.0, and what comes back. Pure.

use huxflux_kernel::EntryId;
use huxflux_protocol::Tag;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::links_extension::Signed;

/// Much more than anyone wants to read in a chat.
const MOST_LETTERS: usize = 20_000;
const MOST_ID: usize = 500;

/// A message to a bot. It has the ID of the entry in the chat, so the same one is never carried out twice.
pub(crate) fn message(
    entry: EntryId,
    text: &str,
    signed: &Signed,
    (context, task): (Option<&str>, Option<&str>),
) -> Value {
    let mut message = Map::from_iter([
        ("messageId".into(), json!(entry)),
        ("role".into(), json!("ROLE_USER")),
        ("parts".into(), json!([{ "text": text }])),
        ("extensions".into(), json!([crate::links_extension::EXTENSION])),
        ("metadata".into(), signed.metadata()),
    ]);
    message.extend(context.map(|id| ("contextId".into(), json!(id))));
    message.extend(task.map(|id| ("taskId".into(), json!(id))));
    json!({
        "message": message,
        "configuration": { "returnImmediately": true, "acceptedOutputModes": ["text/plain"] },
    })
}

#[derive(Debug, Deserialize)]
pub(crate) struct Sent {
    task: Option<Task>,
    message: Option<Message>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Task {
    id: String,
    context_id: Option<String>,
    status: Status,
    #[serde(default)]
    artifacts: Vec<Artifact>,
}

#[derive(Debug, Deserialize)]
struct Status {
    state: String,
    message: Option<Message>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    context_id: Option<String>,
    #[serde(default)]
    parts: Vec<Part>,
    metadata: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
struct Artifact {
    #[serde(default)]
    parts: Vec<Part>,
}

#[derive(Debug, Deserialize)]
struct Part {
    text: Option<String>,
}

/// How it is with a message now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) context: Option<String>,
    pub(crate) now: Now,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// It works on this task.
    Working(String),
    /// `task` waits for more words.
    Said { text: String, tags: Vec<Tag>, task: Option<String> },
    /// It ended without anything that a person could read.
    Nothing { failed: bool },
}

fn text(parts: &[Part]) -> String {
    let all: Vec<_> = parts.iter().filter_map(|part| part.text.as_deref()).collect();
    let all = all.join("\n\n");
    if all.chars().count() <= MOST_LETTERS {
        return all.trim().to_owned();
    }
    all.chars().take(MOST_LETTERS).chain("… (cut here)".chars()).collect()
}

impl Sent {
    /// `None` if it has another form.
    pub(crate) fn reply(self) -> Option<Reply> {
        match (self.task, self.message) {
            (Some(task), _) => task.reply(),
            (None, Some(message)) => {
                let text = text(&message.parts);
                let tags = tags(Some(&message));
                let now = said(text, tags, None).unwrap_or(Now::Nothing { failed: false });
                Some(Reply { context: known(message.context_id), now })
            }
            (None, None) => None,
        }
    }
}

fn known(id: Option<String>) -> Option<String> {
    id.filter(|id| !id.is_empty() && id.len() <= MOST_ID)
}

fn said(text: String, tags: Vec<Tag>, task: Option<String>) -> Option<Now> {
    (!text.is_empty()).then_some(Now::Said { text, tags, task })
}

/// A wrong tag only loses the tag, because the answer is for whoever asked anyway.
fn tags(message: Option<&Message>) -> Vec<Tag> {
    let metadata = message.and_then(|message| message.metadata.as_ref());
    Signed::read(metadata).map(|signed| signed.tags()).unwrap_or_default()
}

impl Task {
    pub(crate) fn reply(self) -> Option<Reply> {
        let id = known(Some(self.id))?;
        let message = self.status.message.as_ref();
        let words = message.map(|message| text(&message.parts)).unwrap_or_default();
        let made = self.artifacts.iter().map(|one| text(&one.parts)).filter(|text| !text.is_empty());
        let made = made.collect::<Vec<_>>().join("\n\n");
        let tags = tags(message);
        let now = match self.status.state.as_str() {
            "TASK_STATE_SUBMITTED" | "TASK_STATE_WORKING" => Now::Working(id),
            "TASK_STATE_INPUT_REQUIRED" | "TASK_STATE_AUTH_REQUIRED" => {
                said(words, tags, Some(id)).unwrap_or(Now::Nothing { failed: false })
            }
            "TASK_STATE_COMPLETED" => said(if made.is_empty() { words } else { made }, tags, None)
                .unwrap_or(Now::Nothing { failed: false }),
            "TASK_STATE_FAILED" | "TASK_STATE_REJECTED" | "TASK_STATE_CANCELED" => {
                said(words, tags, None).unwrap_or(Now::Nothing { failed: true })
            }
            _ => return None,
        };
        Some(Reply { context: known(self.context_id), now })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(answer: Value) -> Option<Reply> {
        serde_json::from_value::<Sent>(answer).unwrap().reply()
    }

    fn task(state: &str, more: &Value) -> Value {
        let mut task = json!({ "id": "t", "contextId": "c", "status": { "state": state } });
        task.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "task": task })
    }

    fn of(text: &str, task: Option<&str>) -> Now {
        Now::Said { text: text.into(), tags: vec![], task: task.map(Into::into) }
    }

    #[test]
    fn each_state_says_what_comes_next() {
        let words =
            json!({ "state": "TASK_STATE_INPUT_REQUIRED", "message": { "parts": [{ "text": "Which?" }] } });
        for (answer, expected) in [
            (json!({ "message": { "parts": [{ "text": "Hi" }, { "data": {} }] } }), of("Hi", None)),
            (json!({ "message": { "parts": [] } }), Now::Nothing { failed: false }),
            (task("TASK_STATE_WORKING", &json!({})), Now::Working("t".into())),
            (
                task("TASK_STATE_COMPLETED", &json!({ "artifacts": [{ "parts": [{ "text": "Done" }] }] })),
                of("Done", None),
            ),
            (task("TASK_STATE_COMPLETED", &json!({})), Now::Nothing { failed: false }),
            (task("TASK_STATE_FAILED", &json!({})), Now::Nothing { failed: true }),
            (task("x", &json!({ "status": words })), of("Which?", Some("t"))),
        ] {
            assert_eq!(reply(answer.clone()).unwrap().now, expected, "{answer}");
        }
        assert_eq!(reply(json!({})), None);
        assert_eq!(reply(task("TASK_STATE_UNSPECIFIED", &json!({}))), None);
    }

    #[test]
    fn a_long_answer_is_cut_and_a_wrong_tag_is_ignored() {
        let metadata = json!({ crate::links_extension::EXTENSION: { "tags": [{ "kind": "huxflux" }] } });
        let long = "a".repeat(MOST_LETTERS + 1);
        let answer = json!({ "message": { "parts": [{ "text": long }], "metadata": metadata } });
        let Now::Said { text, tags, .. } = reply(answer).unwrap().now else { panic!() };
        assert!(text.ends_with("a… (cut here)") && tags.is_empty());
    }
}
