//! The parts of ACP version 1 that we use. Fields we don't know are ignored.

use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const VERSION: u64 = 1;
pub(crate) const SIGN_IN_REQUIRED: i64 = -32000;
pub(crate) const UNKNOWN_METHOD: i64 = -32601;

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
}

pub(crate) fn initialize() -> Value {
    json!({
        "protocolVersion": VERSION,
        "clientInfo": { "name": "huxflux", "title": "Huxflux", "version": env!("CARGO_PKG_VERSION") },
        "clientCapabilities": {
            "elicitation": { "form": {} },
            "session": { "configOptions": { "boolean": {} }, "tokenUsage": {} },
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                more_folders: false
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
                more_folders: true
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
                more_folders: false
            }
        );
    }
}
