//! What the user can do about something that waits, ready to send.

use huxflux_agents::{SecretFor, WantedSecret};
use huxflux_profiles::CredentialContent;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

/// One thing that the user can do, such as for a button. It is a usual request of this API, so it can be refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = NeedAnswer)]
pub struct Answer {
    /// For people.
    pub label: String,
    pub method: Method,
    /// With everything that belongs to it, such as a query.
    pub address: String,
    /// Send it as it is, once the `inputs` are in it. Missing if the request has no content.
    pub body: Option<Value>,
    /// What the user has to say first. Don't offer this answer if you don't know the `kind` of one that is needed.
    pub inputs: Vec<Input>,
    /// Something can be lost for good, so ask the user once more.
    pub destroys: bool,
    /// The reply has an `address` to open in the user's browser, and a `code` that the page there shows too.
    pub opens_page: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "UPPERCASE")]
#[schema(as = NeedMethod)]
pub enum Method {
    Post,
    Put,
    Delete,
}

/// Something that the user types or chooses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = NeedInput)]
pub struct Input {
    /// Where it belongs in `body`, as a JSON Pointer such as `/answer/content`. What is there already is the
    /// value of today.
    pub at: String,
    /// For people.
    pub label: String,
    /// Otherwise leave it out if the user says nothing.
    pub is_needed: bool,
    pub takes: Takes,
}

/// What an input takes. Newer hubs can have more kinds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(as = NeedInputKind)]
pub enum Takes {
    Text {},
    /// A whole number.
    Number {
        at_least: u64,
    },
    /// The `value` of one of these.
    Choice {
        options: Vec<Choice>,
    },
    /// An object that fits this JSON Schema. Each field is a text, a number, a boolean or a list of choices.
    Form {
        schema: Value,
    },
    /// The ID of an agent from `/v1/agents`.
    Agent {},
    /// The ID of a machine from `/v1/machines`.
    Machine {},
    /// The name of a harness that is installed on the machine that the user chooses, from `/v1/machines`.
    Harness {},
    /// The ID of a repository from `/v1/repositories`.
    Repository {},
    /// The ID of a saved credential from `/v1/credentials`.
    Credential {},
    /// A `NewCredential` with something secret. Hide it while the user types, and never save it in the app.
    NewCredential {
        /// What the form starts with. An agent wrote it, so let the user check and change all of it.
        suggested: CredentialContent,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = NeedInputChoice)]
pub struct Choice {
    /// For people.
    pub label: String,
    pub value: Value,
}

impl Answer {
    pub(crate) fn post(label: impl Into<String>, address: impl Into<String>, body: Value) -> Self {
        Self {
            label: label.into(),
            method: Method::Post,
            address: address.into(),
            body: Some(body),
            inputs: Vec::new(),
            destroys: false,
            opens_page: false,
        }
    }

    pub(crate) fn needs(mut self, at: &str, label: &str, takes: Takes) -> Self {
        self.inputs.push(Input { at: at.into(), label: label.into(), is_needed: true, takes });
        self
    }

    pub(crate) fn can_have(mut self, at: &str, label: &str, takes: Takes) -> Self {
        self.inputs.push(Input { at: at.into(), label: label.into(), is_needed: false, takes });
        self
    }
}

/// What a harness asks. An app that is older than the question can't answer it here, and neither can this hub.
pub(crate) fn to_question(at: &str, content: &Value) -> Vec<Answer> {
    let text = |value: &Value, name| value.get(name).and_then(Value::as_str).map(ToOwned::to_owned);
    match content.get("kind").and_then(Value::as_str) {
        Some("permission") => {
            let choices = content.get("choices").and_then(Value::as_array).into_iter().flatten();
            let answer = |choice: &Value| {
                let id = text(choice, "optionId")?;
                let label = text(choice, "name").unwrap_or_else(|| id.clone());
                Some(Answer::post(label, at, json!({ "answer": { "choice": id } })))
            };
            choices.filter_map(answer).collect()
        }
        Some("form") => {
            let schema = content.get("schema").cloned().unwrap_or_else(|| json!({ "type": "object" }));
            vec![
                Answer::post("Send", at, json!({ "answer": { "content": {} } })).needs(
                    "/answer/content",
                    "Your answer",
                    Takes::Form { schema },
                ),
                Answer::post("Decline", at, json!({ "answer": { "content": null } })),
            ]
        }
        _ => Vec::new(),
    }
}

pub(crate) fn to_secret(at: &str, may_be_for: &[SecretFor], wanted: &WantedSecret) -> Vec<Answer> {
    let options = || {
        let option = |to: &SecretFor| Choice { label: whom(*to).into(), value: json!(to) };
        Takes::Choice { options: may_be_for.iter().map(option).collect() }
    };
    let new = Takes::NewCredential { suggested: wanted.suggested.clone() };
    vec![
        Answer::post("Give it", at, json!({ "answer": "give" }))
            .needs("/credential", "The secret", new)
            .needs("/to", "Who can use it", options()),
        Answer::post("Use a saved one", at, json!({ "answer": "use" }))
            .needs("/credential", "Saved secret", Takes::Credential {})
            .needs("/to", "Who can use it", options()),
        Answer::post("Later", at, json!({ "answer": "later" })),
        Answer::post("Refuse", at, json!({ "answer": "refuse" })),
    ]
}

const fn whom(to: SecretFor) -> &'static str {
    match to {
        SecretFor::Worker => "Only this agent",
        SecretFor::Sandbox => "Everyone in its sandbox",
        SecretFor::Project => "Everyone in its project",
        SecretFor::Everyone => "All agents",
    }
}

pub(crate) fn to_agent(at: &str) -> Vec<Answer> {
    vec![
        Answer::post("Go on", at, json!({ "text": "Go on." })),
        Answer::post("Write a message", at, json!({})).needs("/text", "Message", Takes::Text {}),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_of_a_permission_is_an_answer() {
        let choices =
            json!([{ "optionId": "a", "name": "Allow", "kind": "allow_once" }, { "optionId": "b" }]);
        let answers = to_question("/x", &json!({ "kind": "permission", "choices": choices }));
        let shown: Vec<_> =
            answers.iter().map(|one| (one.label.as_str(), one.body.clone().unwrap())).collect();
        let choice = |id| json!({ "answer": { "choice": id } });
        assert_eq!(shown, [("Allow", choice("a")), ("b", choice("b"))]);
    }

    #[test]
    fn a_question_from_the_future_has_no_answers() {
        assert_eq!(to_question("/x", &json!({ "kind": "drawing" })), []);
    }
}
