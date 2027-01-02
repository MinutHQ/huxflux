//! Conversations that the fake agent had before, as a harness keeps those of a terminal.

#![expect(clippy::disallowed_methods, reason = "a part of a small program of its own, not of a server")]

use serde_json::{Value, json};

use crate::fake_agent::Agent;

/// Names a file with them: a list of sessions as in ACP, each with its `updates`. Without it, there are none.
pub const SAVED: &str = "HUXFLUX_FAKE_SAVED";
/// So many are listed at once.
const PAGE: usize = 2;
const HIDDEN: &str = "updates";

/// A made-up conversation, for the file that `SAVED` names.
pub fn saved(session: &str, folder: &str, title: &str, updates: &[Value]) -> Value {
    let at = "2026-05-01T10:00:00.000Z";
    json!({ "sessionId": session, "cwd": folder, "title": title, "updatedAt": at, HIDDEN: updates })
}

/// By `user` or `agent`.
pub fn words(who: &str, message: &str, text: &str) -> Value {
    let content = json!({ "type": "text", "text": text });
    json!({ "sessionUpdate": format!("{who}_message_chunk"), "messageId": message, "content": content })
}

fn all() -> Vec<Value> {
    let Ok(file) = std::env::var(SAVED) else { return Vec::new() };
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

fn one(params: &Value) -> Option<Value> {
    let is_wanted = |one: &Value| one.get("sessionId") == params.get("sessionId");
    all().into_iter().find(|one| is_wanted(one) && one.get("cwd") == params.get("cwd"))
}

pub(crate) fn any() -> bool {
    std::env::var(SAVED).is_ok()
}

pub(crate) fn has(params: &Value) -> bool {
    one(params).is_some()
}

pub(crate) fn list(id: &Value, params: &Value) {
    let begin: usize = params.get("cursor").and_then(Value::as_str).map_or(0, |at| at.parse().unwrap());
    let mut sessions = all();
    let next = (begin + PAGE < sessions.len()).then(|| (begin + PAGE).to_string());
    for one in &mut sessions {
        one.as_object_mut().unwrap().remove(HIDDEN);
    }
    let sessions: Vec<_> = sessions.into_iter().skip(begin).take(PAGE).collect();
    Agent::reply(id, &json!({ "sessions": sessions, "nextCursor": next }));
}

pub(crate) fn read(id: &Value, params: &Value) {
    let Some(mut one) = one(params) else { return Agent::fail(id, -32602, "No such session") };
    let session = params.get("sessionId").and_then(Value::as_str).unwrap();
    for update in one.get_mut(HIDDEN).unwrap().as_array_mut().unwrap() {
        // For one of a helper.
        let of = update.as_object_mut().unwrap().remove("of");
        Agent::update(of.as_ref().and_then(Value::as_str).unwrap_or(session), update);
    }
    Agent::reply(id, &json!({}));
}
