//! What A2A 1.0 says, in the words of this hub and back. Pure.

use huxflux_kernel::{AgentId, Error, OutsideRequestId, RequestId, Result};
use huxflux_links::Signed;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{
    connections_mcp_tasks::time,
    connections_model::{Kind, NewRequest, Progress, State},
    connections_results::Made,
    connections_voice::Voice,
};

/// Our own fields in `metadata` start with this.
const OURS: &str = "huxflux/";
const QUESTION: &str = "question";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Sent {
    pub(crate) message: Message,
    #[serde(default)]
    pub(crate) configuration: Configuration,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Configuration {
    pub(crate) return_immediately: bool,
    pub(crate) task_push_notification_config: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Message {
    #[serde(rename = "messageId")]
    id: String,
    #[serde(default)]
    pub(crate) context_id: String,
    #[serde(default)]
    pub(crate) task_id: String,
    #[serde(default)]
    parts: Vec<Part>,
    #[serde(default)]
    metadata: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
struct Part {
    text: Option<String>,
    data: Option<Value>,
}

/// What the message is for.
#[derive(Debug, PartialEq)]
pub(crate) enum Wanted {
    New(NewRequest),
    /// For a task that goes on: an answer or more to do.
    More {
        id: OutsideRequestId,
        text: String,
        data: Option<Value>,
        question: Option<RequestId>,
        voice: Voice,
    },
}

fn invalid(text: impl Into<String>) -> Error {
    Error::invalid("invalid_arguments", text)
}

impl Message {
    /// The same message is carried out once, however often it arrives.
    pub(crate) fn key(&self) -> String {
        format!("a2a:{}", self.id)
    }

    pub(crate) fn context(&self) -> Result<Option<AgentId>> {
        let missing = |_| Error::not_found("conversation_not_found", "You have no such conversation.");
        Some(&self.context_id).filter(|id| !id.is_empty()).map(|id| id.parse().map_err(missing)).transpose()
    }

    /// What the other system says about who wrote it and who it is for.
    fn voice(&self) -> Result<Voice> {
        let signed = Signed::read(self.metadata.as_ref())?;
        Ok(Voice { from: signed.writer(), tags: signed.tags() })
    }

    pub(crate) fn wanted(&self) -> Result<Wanted> {
        if self.id.is_empty() {
            return Err(invalid("The message needs a `messageId`."));
        }
        let is_known = |part: &Part| part.text.is_some() || part.data.is_some();
        if !self.parts.iter().all(is_known) {
            let text = "Send text or data. Files have to be in the repository or in the text.";
            return Err(Error::invalid("content_type_not_supported", text));
        }
        let voice = self.voice()?;
        let mut ours = Map::new();
        for (name, value) in self.metadata.iter().flatten() {
            if let Some(name) = name.strip_prefix(OURS) {
                ours.insert(name.to_owned(), value.clone());
            }
        }
        let texts: Vec<_> = self.parts.iter().filter_map(|part| part.text.as_deref()).collect();
        let data = self.parts.iter().find_map(|part| part.data.clone());
        if self.task_id.is_empty() {
            let mut all: Vec<_> = texts.into_iter().map(ToOwned::to_owned).collect();
            all.extend(self.parts.iter().filter_map(|part| part.data.as_ref()).map(Value::to_string));
            ours.insert("text".into(), json!(all.join("\n\n")));
            let new: NewRequest = serde_json::from_value(Value::Object(ours))
                .map_err(|error| invalid(format!("The metadata is wrong: {error}")))?;
            let (to, new) = (self.context()?, NewRequest { voice, ..new });
            return match (to, new.kind) {
                (None, Kind::Message) => Err(invalid("Name the `contextId` that this belongs to.")),
                (None, _) => Ok(Wanted::New(new)),
                (Some(_), _) => Ok(Wanted::New(NewRequest { kind: Kind::Message, to, ..new })),
            };
        }
        let missing = |_| Error::not_found("request_not_found", "You have no such task.");
        let id = self.task_id.parse().map_err(missing)?;
        let question = ours.get(QUESTION).map(|id| serde_json::from_value(id.clone()));
        let question = question.transpose().map_err(|_| invalid("There is no such question."))?;
        Ok(Wanted::More { id, text: texts.join("\n\n"), data, question, voice })
    }
}

/// Whether the caller can do something now, or nothing more will happen.
pub(crate) fn is_settled(progress: &Progress) -> bool {
    progress.state != State::Working || progress.told.needs_user
}

fn state(progress: &Progress) -> &'static str {
    match progress.state {
        State::Working if progress.told.needs_user => "TASK_STATE_AUTH_REQUIRED",
        State::Working => "TASK_STATE_WORKING",
        State::InputRequired => "TASK_STATE_INPUT_REQUIRED",
        State::Completed => "TASK_STATE_COMPLETED",
        State::Failed => "TASK_STATE_FAILED",
        State::Cancelled => "TASK_STATE_CANCELED",
    }
}

/// The state, and whether it needs the user. `None` for one that no task here ever has.
pub(crate) fn read_state(name: &str) -> Option<(State, bool)> {
    Some(match name {
        "TASK_STATE_WORKING" => (State::Working, false),
        "TASK_STATE_AUTH_REQUIRED" => (State::Working, true),
        "TASK_STATE_INPUT_REQUIRED" => (State::InputRequired, false),
        "TASK_STATE_COMPLETED" => (State::Completed, false),
        "TASK_STATE_FAILED" => (State::Failed, false),
        "TASK_STATE_CANCELED" => (State::Cancelled, false),
        _ => return None,
    })
}

pub(crate) fn status(progress: &Progress) -> Value {
    let mut parts = Vec::new();
    for question in &progress.questions {
        parts.push(json!({ "text": question.text }));
        let data = json!({ "question": question.id, "schema": question.schema });
        parts.push(json!({ "data": data, "mediaType": "application/json" }));
    }
    let failure = progress.result.as_ref().filter(|_| progress.state == State::Failed);
    if let Some(text) = progress.told.waits_for.as_ref().or(failure) {
        parts.push(json!({ "text": text }));
    }
    let request = &progress.request;
    let at = time(request.changed_at_ms);
    let mut status = json!({ "state": state(progress), "timestamp": at });
    if let Some(status) = status.as_object_mut().filter(|_| !parts.is_empty()) {
        let message = json!({
            "messageId": format!("{}-{}", request.id, request.changed_at_ms), "role": "ROLE_AGENT",
            "taskId": request.id, "contextId": request.agent, "parts": parts,
        });
        status.insert("message".into(), message);
    }
    status
}

/// Without artifacts.
pub(crate) fn task(progress: &Progress) -> Value {
    let request = &progress.request;
    json!({
        "id": request.id, "contextId": request.agent, "status": status(progress),
        "metadata": { "huxflux/kind": request.kind, "huxflux/title": request.title },
    })
}

/// The answer in plain words comes first, on its own. What it is made of follows.
pub(crate) fn summary(progress: &Progress) -> Option<Value> {
    let text = progress.result.as_ref().filter(|_| progress.state == State::Completed)?;
    Some(json!({ "artifactId": "result", "name": "Result", "parts": [{ "text": text }] }))
}

pub(crate) fn pull_requests(urls: &[String]) -> Option<Value> {
    let links = |url: &String| json!({ "url": url, "mediaType": "text/html" });
    let parts: Vec<_> = urls.iter().map(links).collect();
    (!urls.is_empty()).then(|| json!({ "artifactId": "pulls", "name": "Pull requests", "parts": parts }))
}

/// `left_out` are files that are too large to send along.
pub(crate) fn artifact(made: &Made, parts: &[Value], left_out: &[&str]) -> Value {
    let mut metadata = json!({ "huxflux/kind": made.kind, "huxflux/entry": made.entry });
    if let Some(metadata) = metadata.as_object_mut().filter(|_| !left_out.is_empty()) {
        metadata.insert("huxflux/left_out".into(), json!(left_out));
    }
    json!({
        "artifactId": format!("{}-v{}", made.id, made.version), "name": made.title,
        "description": made.text, "parts": parts, "metadata": metadata,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(message: Value) -> Result<Wanted> {
        serde_json::from_value::<Message>(message).unwrap().wanted()
    }

    #[test]
    fn a_message_starts_work_or_goes_on_with_it() {
        let text = json!([{ "text": "Fix it" }, { "data": { "a": 1 } }]);
        let metadata = json!({ "huxflux/kind": "task", "huxflux/machine": "laptop", "other": 1 });
        let new = read(json!({ "messageId": "m", "parts": text, "metadata": metadata })).unwrap();
        let Wanted::New(new) = new else { panic!() };
        assert_eq!((new.kind, new.text.as_str()), (Kind::Task, "Fix it\n\n{\"a\":1}"));
        assert_eq!(new.machine.as_deref(), Some("laptop"));

        let agent = AgentId::generate();
        let more = read(json!({ "messageId": "m", "contextId": agent, "parts": text })).unwrap();
        let Wanted::New(more) = more else { panic!() };
        assert_eq!((more.kind, more.to), (Kind::Message, Some(agent)));

        let (id, question) = (OutsideRequestId::generate(), RequestId::generate());
        let metadata = json!({ "huxflux/question": question });
        let answer = json!({ "messageId": "m", "taskId": id, "parts": text, "metadata": metadata });
        let expected = Wanted::More {
            id,
            text: "Fix it".into(),
            data: Some(json!({ "a": 1 })),
            question: Some(question),
            voice: Voice::default(),
        };
        assert_eq!(read(answer).unwrap(), expected);
    }

    #[test]
    fn what_a_message_can_not_ask_for() {
        let text = json!([{ "text": "x" }]);
        for (message, code) in [
            (json!({ "messageId": "", "parts": text }), "invalid_arguments"),
            (json!({ "messageId": "m", "parts": [{ "raw": "eA==" }] }), "content_type_not_supported"),
            (
                json!({ "messageId": "m", "parts": [{ "url": "https://a.dev" }] }),
                "content_type_not_supported",
            ),
            (json!({ "messageId": "m", "contextId": "x", "parts": text }), "conversation_not_found"),
            (json!({ "messageId": "m", "taskId": "x", "parts": text }), "request_not_found"),
            (
                json!({ "messageId": "m", "parts": text, "metadata": { "huxflux/access": "all" } }),
                "invalid_arguments",
            ),
            (
                json!({ "messageId": "m", "parts": text, "metadata": { "huxflux/to": AgentId::generate() } }),
                "invalid_arguments",
            ),
        ] {
            assert_eq!(read(message.clone()).unwrap_err().code(), code, "{message}");
        }
    }
}
