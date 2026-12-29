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
        "clientCapabilities": { "elicitation": { "form": {} }, "session": { "configOptions": { "boolean": {} } } },
    })
}

/// What the agent can do, from its answer to `initialize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Abilities {
    pub(crate) resume: bool,
    pub(crate) load: bool,
    pub(crate) steer: bool,
}

pub(crate) fn abilities(answer: &Value) -> Abilities {
    let has =
        |path: &str| answer.pointer(path).is_some_and(|value| !value.is_null() && value != &json!(false));
    Abilities {
        resume: has("/agentCapabilities/sessionCapabilities/resume"),
        load: has("/agentCapabilities/loadSession"),
        steer: has("/_meta/steering/supported"),
    }
}

pub(crate) fn text(text: &str) -> Value {
    json!([{ "type": "text", "text": text }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abilities_are_read_from_real_answers() {
        let pi = json!({
            "_meta": { "steering": { "supported": true } },
            "agentCapabilities": { "loadSession": true, "sessionCapabilities": { "list": {}, "close": {} } },
        });
        assert_eq!(abilities(&pi), Abilities { resume: false, load: true, steer: true });
        let claude = json!({
            "_meta": { "steering": { "supported": true } },
            "agentCapabilities": { "loadSession": true, "sessionCapabilities": { "resume": {} } },
        });
        assert_eq!(abilities(&claude), Abilities { resume: true, load: true, steer: true });
        let least = json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": false } });
        assert_eq!(abilities(&least), Abilities { resume: false, load: false, steer: false });
    }
}
