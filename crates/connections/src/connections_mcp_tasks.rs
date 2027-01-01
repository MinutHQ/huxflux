//! Requests as tasks of MCP, for clients that say that they know the Tasks extension.
//! Follows specification 2026-07-28 of the extension. Its address is in the README.

use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, RequestId, Result};
use huxflux_store::Tx;
use jiff::Timestamp;
use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::{
    commands::answer::answer,
    connections_mcp_tools::{called, whole},
    connections_model::{Progress, State},
    connections_queries::progress,
    connections_voice::Voice,
};

pub(crate) const TASKS: &str = "io.modelcontextprotocol/tasks";
/// How often a client should ask, unless it follows events.
const POLL_MS: u32 = 5000;

pub(crate) fn time(at_ms: i64) -> String {
    Timestamp::from_millisecond(at_ms).unwrap_or_default().to_string()
}

/// A result that says that the work goes on.
pub(crate) fn started(progress: &Progress) -> Value {
    let mut task = described(progress);
    if let Some(task) = task.as_object_mut() {
        task.insert("resultType".into(), json!("task"));
    }
    task
}

/// A failure of the work is a result too. The status `failed` is only for errors of the protocol.
fn described(progress: &Progress) -> Value {
    let status = match progress.state {
        State::Working => "working",
        State::InputRequired => "input_required",
        State::Completed | State::Failed => "completed",
        State::Cancelled => "cancelled",
    };
    let mut task = json!({
        "taskId": progress.request.id,
        "status": status,
        "createdAt": time(progress.request.created_at_ms),
        "lastUpdatedAt": time(progress.request.changed_at_ms),
        "ttlMs": null,
        "pollIntervalMs": POLL_MS,
    });
    if let (Some(waits_for), Some(task)) = (&progress.told.waits_for, task.as_object_mut()) {
        task.insert("statusMessage".into(), json!(waits_for));
    }
    task
}

pub(crate) fn get(connection: &Connection, me: ConnectionId, id: OutsideRequestId) -> Result<Value> {
    let progress = progress(connection, me, id)?;
    let mut task = described(&progress);
    let Some(fields) = task.as_object_mut() else { return Ok(task) };
    if matches!(progress.state, State::Completed | State::Failed) {
        fields.insert("result".into(), called(&whole(connection, &progress)?));
    }
    if progress.state == State::InputRequired {
        let questions = progress.questions.iter().map(|one| {
            let params = json!({ "mode": "form", "message": one.text, "requestedSchema": one.schema });
            (one.id.to_string(), json!({ "method": "elicitation/create", "params": params }))
        });
        fields.insert("inputRequests".into(), Value::Object(questions.collect::<Map<_, _>>()));
    }
    Ok(task)
}

/// After this, a task never changes.
pub(crate) fn has_ended(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("completed" | "cancelled" | "failed"))
}

/// Answers to questions that aren't open any more are ignored, as the extension wants it.
pub(crate) fn update(tx: &mut Tx<'_>, me: ConnectionId, id: OutsideRequestId, answers: &Value) -> Result<()> {
    let wrong = || Error::invalid("invalid_arguments", "`inputResponses` needs an answer for each question.");
    let open = progress(tx.connection(), me, id)?.questions;
    for (question, given) in answers.as_object().ok_or_else(wrong)? {
        let Ok(question) = question.parse::<RequestId>() else { continue };
        if !open.iter().any(|one| one.id == question) {
            continue;
        }
        let content = match given.get("action").and_then(Value::as_str) {
            Some("accept") => Some(given.get("content").ok_or_else(wrong)?),
            Some("decline" | "cancel") => None,
            _ => return Err(wrong()),
        };
        answer(tx, me, (id, question), content, &Voice::default())?;
    }
    Ok(())
}
