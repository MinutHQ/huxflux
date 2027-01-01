//! How an app keeps a transcript up to date with events.

use serde_json::{Value, json};

/// Oldest first, and without what only matters for loading older ones.
pub(crate) fn entries(transcript: &Value) -> Vec<Value> {
    let mut all = transcript.as_array().unwrap().clone();
    all.reverse();
    for entry in &mut all {
        entry.as_object_mut().unwrap().remove("position");
    }
    all
}

/// As the guide for app builders says it.
pub(crate) fn follow(entries: &mut Vec<Value>, event: &Value) {
    let data = &event["data"];
    let known = entries.iter_mut().find(|entry| entry["id"] == data["id"]);
    match (event["type"].as_str().unwrap(), known) {
        ("entry.added", None) => {
            let mut entry = data.clone();
            entry["seq"] = event["seq"].clone();
            entry["at_ms"] = event["at_ms"].clone();
            entries.push(entry);
        }
        ("entry.changed", Some(entry)) => entry["content"] = data["content"].clone(),
        ("entry.text", Some(entry)) => {
            let text = entry["content"]["text"].as_str().unwrap().to_owned();
            entry["content"]["text"] = json!(text + data["text"].as_str().unwrap());
        }
        _ => {}
    }
}
