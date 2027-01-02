//! The parts of ACP version 1 that we use. Fields we don't know are ignored.

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const VERSION: u64 = 1;
pub(crate) const SIGN_IN_REQUIRED: i64 = -32000;
/// While a conversation is open, the only thing that a message names is the conversation.
pub(crate) const NOT_FOUND: i64 = -32002;
pub(crate) const USAGE_LIMIT: i64 = -32003;
pub(crate) const UNKNOWN_METHOD: i64 = -32601;

/// The agent asks the user to fill something in.
pub(crate) const FORM: &str = "elicitation/create";

/// Adds a message to the running turn. Not in ACP yet, but the adapters for Claude, Codex and Pi share it.
pub(crate) const STEER: &str = "_session/steering";

#[derive(Debug, Deserialize)]
pub(crate) struct Message {
    pub(crate) id: Option<Value>,
    pub(crate) method: Option<String>,
    #[serde(default)]
    pub(crate) params: Value,
    #[serde(default)]
    pub(crate) result: Value,
    pub(crate) error: Option<Problem>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Problem {
    pub(crate) code: i64,
    pub(crate) message: String,
    #[serde(default)]
    pub(crate) data: Value,
}

impl Problem {
    /// When a usage limit is over, if the harness says so.
    pub(crate) fn resets_at_ms(&self) -> Option<i64> {
        let at: Timestamp = self.data.get("resetsAt")?.as_str()?.parse().ok()?;
        Some(at.as_millisecond())
    }
}

pub(crate) fn initialize() -> Value {
    json!({
        "protocolVersion": VERSION,
        "clientInfo": { "name": "huxflux", "title": "Huxflux", "version": env!("CARGO_PKG_VERSION") },
        "clientCapabilities": {
            "elicitation": { "form": {} },
            "session": { "configOptions": { "boolean": {} }, "tokenUsage": {}, "cursors": {}, "compaction": {} },
        },
    })
}

/// What the agent can do, from its answer to `initialize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each says something else")]
pub(crate) struct Abilities {
    /// The method that continues an earlier conversation.
    pub(crate) continue_with: Option<&'static str>,
    pub(crate) steer: bool,
    pub(crate) mcp_http: bool,
    pub(crate) images: bool,
    pub(crate) more_folders: bool,
    pub(crate) fork: bool,
}

pub(crate) fn abilities(answer: &Value) -> Abilities {
    let has =
        |path: &str| answer.pointer(path).is_some_and(|value| !value.is_null() && value != &json!(false));
    Abilities {
        continue_with: if has("/agentCapabilities/sessionCapabilities/resume") {
            Some("session/resume")
        } else {
            // It repeats the whole conversation, so this is the second choice.
            has("/agentCapabilities/loadSession").then_some("session/load")
        },
        steer: has("/_meta/steering/supported"),
        mcp_http: has("/agentCapabilities/mcpCapabilities/http"),
        images: has("/agentCapabilities/promptCapabilities/image"),
        more_folders: has("/agentCapabilities/sessionCapabilities/additionalDirectories"),
        fork: has("/agentCapabilities/sessionCapabilities/fork"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_usage_limit_is_read_and_never_guessed() {
        let resets = |error: Value| serde_json::from_value::<Problem>(error).unwrap().resets_at_ms();
        let with = |data: Value| resets(json!({ "code": -32003, "message": "", "data": data }));
        assert_eq!(with(json!({ "resetsAt": "1970-01-01T00:00:02Z", "meterId": "five_hour" })), Some(2000));
        assert_eq!(with(json!({ "resetsAt": "1970-01-01T01:00:02+01:00" })), Some(2000));
        for unknown in [json!({}), json!(null), json!({ "resetsAt": null }), json!({ "resetsAt": "at 5 pm" })]
        {
            assert_eq!(with(unknown), None);
        }
        assert_eq!(resets(json!({ "code": -32003, "message": "" })), None);
    }

    #[test]
    fn abilities_are_read_from_real_answers() {
        let pi = json!({
            "_meta": { "steering": { "supported": true } },
            "agentCapabilities": { "loadSession": true, "sessionCapabilities": { "list": {}, "close": {} },
                "mcpCapabilities": { "http": false }, "promptCapabilities": { "image": true } },
        });
        assert_eq!(
            abilities(&pi),
            Abilities {
                continue_with: Some("session/load"),
                steer: true,
                mcp_http: false,
                images: true,
                more_folders: false,
                fork: false,
            }
        );
        let claude = json!({
            "_meta": { "steering": { "supported": true } },
            "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true },
                "sessionCapabilities": { "additionalDirectories": {}, "resume": {} },
                "mcpCapabilities": { "http": true, "sse": true } },
        });
        assert_eq!(
            abilities(&claude),
            Abilities {
                continue_with: Some("session/resume"),
                steer: true,
                mcp_http: true,
                images: true,
                more_folders: true,
                fork: false,
            }
        );
        let least = json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": false } });
        assert_eq!(
            abilities(&least),
            Abilities {
                continue_with: None,
                steer: false,
                mcp_http: false,
                images: false,
                more_folders: false,
                fork: false,
            }
        );
    }
}
