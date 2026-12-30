use crate::fake_agent::Agent;
use serde_json::{Map, Value, json};

/// What the fake agent says that it can do.
pub(crate) fn described(has: impl Fn(&str) -> bool) -> Value {
    let mut sessions = Map::new();
    for (ability, missing) in [("resume", "no-resume"), ("additionalDirectories", "one-folder")] {
        if !has(missing) {
            sessions.insert(ability.into(), json!({}));
        }
    }
    json!({
        "protocolVersion": if has("too-new") { 2 } else { 1 },
        "agentCapabilities": {
            "loadSession": has("load"),
            "sessionCapabilities": sessions,
            "promptCapabilities": { "image": !has("blind") },
            "mcpCapabilities": { "http": !has("no-mcp") },
        },
        "_meta": { "steering": { "supported": !has("no-steering") } },
    })
}

/// What can be set, and what applies now.
pub(crate) fn settings(model: &str, mode: &str, fast: bool) -> Value {
    let models = json!([{ "value": "small", "name": "Small" }, { "value": "large", "name": "Large" }]);
    let mut ways = vec![json!({ "value": "ask", "name": "Ask" }), json!({ "value": "edit", "name": "Edit" })];
    if model == "large" {
        ways.push(json!({ "value": "auto", "name": "Auto" }));
    }
    json!([
        { "id": "how", "category": "mode", "name": "Mode", "type": "select",
          "currentValue": mode, "options": ways },
        { "id": "the-model", "category": "model", "name": "Model", "type": "select",
          "currentValue": model, "options": models },
        { "id": "fast", "name": "Fast", "type": "boolean", "currentValue": fast },
    ])
}

/// The user's plan is used up, until this time if there is one.
pub(crate) fn limit(id: &Value, resets_at: &str) {
    let resets_at = Some(resets_at).filter(|at| !at.is_empty());
    let data = json!({ "errorKind": "rate_limit", "resetsAt": resets_at });
    Agent::send(&json!({ "jsonrpc": "2.0", "id": id,
        "error": { "code": -32003, "message": "Quota exceeded", "data": data } }));
}
