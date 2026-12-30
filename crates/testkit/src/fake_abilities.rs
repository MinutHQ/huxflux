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
