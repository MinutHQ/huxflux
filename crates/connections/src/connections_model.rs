//! What an outside agent asks for, and how it goes. Pure.

use huxflux_kernel::{
    AgentId, ConnectionId, EntryId, Error, FileHash, OutsideRequestId, ProjectId, RequestId, Result, TaskId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Those that are still open, of one connection.
pub(crate) const MOST_OPEN: usize = 50;
const MOST_LETTERS: usize = 100_000;
const MOST_LETTERS_IN_KEY: usize = 200;
/// How often agents may have passed something on before it arrives here.
const MOST_HOPS: u32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A new worker does this and says how it went.
    #[default]
    Worker,
    /// More for an agent that worked on an earlier request.
    Message,
    /// A new worker does this, and it is done once the user or the user's gates accept the work.
    Task,
    /// A leader splits this into tasks for several workers.
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    /// An agent asks something that the outside agent can answer.
    InputRequired,
    Completed,
    Failed,
    Cancelled,
}

impl State {
    pub const fn has_ended(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRequest {
    #[serde(default)]
    pub kind: Kind,
    pub text: String,
    pub title: Option<String>,
    /// For `message`: who worked on the earlier request.
    #[serde(skip_deserializing)]
    pub to: Option<AgentId>,
    /// A name or an ID, like the machine. Each can be left out if there is only one to choose from.
    pub repository: Option<String>,
    pub machine: Option<String>,
    pub harness: Option<String>,
    /// For a project: how many workers at once, and how many tokens.
    pub workers: Option<u32>,
    pub tokens: Option<u64>,
    /// How many agents have passed this on.
    #[serde(default)]
    pub hops: u32,
}

impl NewRequest {
    pub(crate) fn check(&self) -> Result<()> {
        check_text(&self.text)?;
        if self.hops > MOST_HOPS {
            let text = "Too many agents have passed this on. It may be going in circles.";
            return Err(Error::denied("too_many_hops", text));
        }
        Ok(())
    }

    /// Tells apart two requests with the same key.
    pub(crate) fn fingerprint(&self) -> Result<String> {
        Ok(FileHash::of(&serde_json::to_vec(self)?).to_string())
    }
}

pub(crate) fn check_text(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err(Error::invalid("text_missing", "Say what to do."));
    }
    if text.chars().count() > MOST_LETTERS {
        return Err(Error::invalid("text_too_long", "Use at most 100,000 characters."));
    }
    Ok(())
}

pub(crate) fn check_key(key: &str) -> Result<()> {
    if key.is_empty() || key.chars().count() > MOST_LETTERS_IN_KEY {
        return Err(Error::invalid("invalid_key", "Use a key of 1 to 200 characters."));
    }
    Ok(())
}

pub(crate) fn request_not_found() -> Error {
    Error::not_found("request_not_found", "You have no such request.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: OutsideRequestId,
    pub connection: ConnectionId,
    pub kind: Kind,
    pub title: String,
    pub agent: AgentId,
    /// Missing for a task or project, and as long as it is only about what the user or the agent wrote.
    pub(crate) message: Option<EntryId>,
    pub task: Option<TaskId>,
    pub project: Option<ProjectId>,
    pub(crate) state: State,
    pub(crate) told: Told,
    pub created_at_ms: i64,
    pub changed_at_ms: i64,
}

/// What there is to say about a request besides its result. If this changes, the outside agent hears of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// What it waits for, if the outside agent can't do anything about it.
    pub waits_for: Option<String>,
    /// Only the hub's user can let it go on.
    pub needs_user: bool,
    pub questions: Vec<RequestId>,
}

/// Something that the outside agent can answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: RequestId,
    pub text: String,
    /// What the answer looks like, in JSON Schema.
    pub schema: Value,
    /// For a permission: how to refuse it. Missing for a form.
    refusal: Option<Value>,
    /// The user or the agent wrote this to the outside agent in the chat. The answer is text too.
    pub(crate) is_words: bool,
}

const CHOICE: &str = "choice";
const ANSWER: &str = "answer";

impl Question {
    /// `None` for one that is not for outside agents.
    pub(crate) fn read(id: RequestId, content: &Value, answers_permissions: bool) -> Option<Self> {
        let text =
            |place: &str| content.pointer(place).and_then(Value::as_str).unwrap_or_default().to_owned();
        match content.get("kind")?.as_str()? {
            "form" => {
                let schema = content.get("schema").filter(|schema| schema.is_object());
                let schema = schema.cloned().unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                Some(Self { id, text: text("/message"), schema, refusal: None, is_words: false })
            }
            "permission" if answers_permissions => {
                let choices = content.get("choices")?.as_array()?.iter();
                let once = |one: &&Value| one.get("kind").and_then(Value::as_str) != Some("allow_always");
                let of = |field: &'static str| move |one: &Value| one.get(field).cloned().unwrap_or_default();
                let is_no = |one: &&Value| one.get("kind").and_then(Value::as_str) == Some("reject_once");
                let refusal = choices.clone().find(is_no).map(of("optionId")).unwrap_or_default();
                let ids: Vec<_> = choices.clone().filter(once).map(of("optionId")).collect();
                let names: Vec<_> = choices.filter(once).map(of("name")).collect();
                let choice = json!({ "type": "string", "enum": ids, "enumNames": names });
                let schema =
                    json!({ "type": "object", "properties": { CHOICE: choice }, "required": [CHOICE] });
                let text = format!("May the agent do this? {}", text("/tool_call/title"));
                Some(Self { id, text, schema, refusal: Some(refusal), is_words: false })
            }
            _ => None,
        }
    }

    pub(crate) fn of_words(id: RequestId, words: &str, by_agent: bool) -> Self {
        let text = format!("{} writes to you: {words}", if by_agent { "The agent" } else { "The user" });
        let schema = json!({
            "type": "object", "properties": { ANSWER: { "type": "string" } }, "required": [ANSWER],
        });
        Self { id, text, schema, refusal: None, is_words: true }
    }

    /// The answer to words. Without content, they are left without one.
    pub(crate) fn words_back(content: Option<&Value>) -> Result<Option<&str>> {
        let Some(content) = content else { return Ok(None) };
        let text = content.get(ANSWER).and_then(Value::as_str).unwrap_or_default();
        check_text(text)?;
        Ok(Some(text))
    }

    /// In the form in which agents get it. Without content, the question is turned down.
    pub(crate) fn answer(&self, content: Option<&Value>) -> Result<Value> {
        let wrong = |text| Err(Error::invalid("invalid_answer", text));
        match (content, &self.refusal) {
            (Some(content), _) if !content.is_object() => {
                wrong("Answer with an object that fits the schema.")
            }
            (Some(content), Some(_)) => match content.get(CHOICE) {
                Some(choice) => Ok(json!({ CHOICE: choice })),
                None => wrong("Say which `choice` you make."),
            },
            (Some(content), None) => Ok(json!({ "content": content })),
            (None, Some(refusal)) if !refusal.is_null() => Ok(json!({ CHOICE: refusal })),
            (None, Some(_)) => wrong("This can't be turned down. Make a `choice`."),
            (None, None) => Ok(Value::Null),
        }
    }
}

/// A request as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub request: Request,
    pub state: State,
    pub told: Told,
    pub questions: Vec<Question>,
    /// What the agent said at the end, or why it failed. Missing until then.
    pub result: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_has_words_and_an_end() {
        let new = |text: &str, hops| NewRequest { text: text.into(), hops, ..NewRequest::default() };
        assert!(new("Fix it", 5).check().is_ok());
        assert_eq!(new("Fix it", 6).check().unwrap_err().code(), "too_many_hops");
        assert_eq!(new(" \n", 0).check().unwrap_err().code(), "text_missing");
        assert_eq!(new(&"ö".repeat(100_001), 0).check().unwrap_err().code(), "text_too_long");
        assert_eq!(new("a", 0).fingerprint().unwrap(), new("a", 0).fingerprint().unwrap());
        assert_ne!(new("a", 0).fingerprint().unwrap(), new("b", 0).fingerprint().unwrap());
        assert!(check_key("a").is_ok() && check_key("").is_err() && check_key(&"a".repeat(201)).is_err());
    }

    #[test]
    fn a_form_is_answered_with_what_it_asks_for() {
        let schema = json!({ "type": "object", "properties": { "name": { "type": "string" } } });
        let content = json!({ "kind": "form", "message": "Which one?", "schema": schema });
        let form = Question::read(RequestId::generate(), &content, false).unwrap();
        assert_eq!((form.text.as_str(), &form.schema), ("Which one?", &schema));
        let answer = json!({ "name": "x" });
        assert_eq!(form.answer(Some(&answer)).unwrap(), json!({ "content": { "name": "x" } }));
        assert_eq!(form.answer(None).unwrap(), Value::Null);
        assert!(form.answer(Some(&json!("x"))).is_err());
    }

    #[test]
    fn words_are_answered_with_words() {
        let words = Question::of_words(RequestId::generate(), "Which one?", false);
        assert_eq!(words.text, "The user writes to you: Which one?");
        assert_eq!(Question::words_back(Some(&json!({ "answer": "blue" }))).unwrap(), Some("blue"));
        assert_eq!(Question::words_back(None).unwrap(), None);
        for wrong in [json!({}), json!({ "answer": " " }), json!("blue")] {
            assert!(Question::words_back(Some(&wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_permission_is_shown_only_to_who_may_give_it_and_never_for_good() {
        let choice = |id: &str, kind: &str| json!({ "optionId": id, "name": id, "kind": kind });
        let choices =
            [choice("yes", "allow_once"), choice("always", "allow_always"), choice("no", "reject_once")];
        let content = json!({ "kind": "permission", "tool_call": { "title": "rm x" }, "choices": choices });
        let id = RequestId::generate();
        assert_eq!(Question::read(id, &content, false), None);
        let question = Question::read(id, &content, true).unwrap();
        assert_eq!(question.schema["properties"]["choice"]["enum"], json!(["yes", "no"]));
        assert!(question.text.contains("rm x"));
        let answer = question.answer(Some(&json!({ "choice": "no", "more": 1 }))).unwrap();
        assert_eq!(answer, json!({ "choice": "no" }));
        assert_eq!(question.answer(None).unwrap(), answer, "turning it down rejects it");
        assert!(question.answer(Some(&json!({}))).is_err());
        assert_eq!(Question::read(id, &json!({ "kind": "new" }), true), None);
    }
}
