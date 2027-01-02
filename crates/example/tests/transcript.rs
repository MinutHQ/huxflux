//! How an app keeps a transcript up to date with events.

use serde_json::{Value, json};

/// Oldest first.
pub(crate) fn entries(transcript: &Value) -> Vec<Value> {
    transcript.as_array().unwrap().iter().rev().cloned().collect()
}

/// As the guide for app builders says it.
pub(crate) fn follow(entries: &mut Vec<Value>, event: &Value) {
    let data = &event["data"];
    let known = entries.iter_mut().find(|entry| entry["id"] == data["id"]);
    match (event["type"].as_str().unwrap(), known) {
        ("entry.added", None) => entries.push(data.clone()),
        ("entry.changed", Some(entry)) => {
            for field in ["content", "ended_at_ms"] {
                entry[field] = data[field].clone();
            }
        }
        ("entry.reactions", Some(entry)) => entry["reactions"] = data["reactions"].clone(),
        ("entry.text", Some(entry)) => {
            let text = entry["content"]["text"].as_str().unwrap().to_owned();
            entry["content"]["text"] = json!(text + data["text"].as_str().unwrap());
        }
        _ => {}
    }
}
