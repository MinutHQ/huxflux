//! The tools for outside agents. Every word here is read in each of their conversations, so there are few.

use std::time::Duration;

use huxflux_access::rights;
use huxflux_agents::{said_last, tokens_of_connection};
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, RequestId, Result};
use huxflux_policy::Caller;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands::{answer::answer, ask::ask, stop_request::stop_request},
    connections_follow::{Desk, Held, NewsOf},
    connections_model::{Kind, NewRequest, Progress, State},
    connections_places::Choices,
    connections_queries::{find, listed, progress},
    connections_results::{MOST_BYTES, described, made_for, pulls_for},
    connections_store::Page,
    connections_voice::Voice,
};

/// Less than what most clients wait for an answer.
const LONGEST_WAIT: u64 = 50;
const LISTED: usize = 20;

/// What a call gave: something to read, or a request that goes on.
pub(crate) enum Given {
    Answer(Value),
    Started(OutsideRequestId),
}

pub(crate) fn definitions(may_start_projects: bool) -> Vec<Value> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let whole = |description: &str| json!({ "type": "integer", "description": description });
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({ "name": name, "description": description, "inputSchema": {
            "type": "object", "properties": properties, "required": required,
        }})
    };
    let request = text("ID of the request");
    let key = text("Any unique text. Sending the same again with it does nothing twice");
    let mut kinds = vec!["worker", "task"];
    let mut start = json!({
        "text": text("What to do, with everything that is needed to know"),
        "title": { "type": "string" },
        "repository": text("Name. Needed if there are several, like the next two"),
        "machine": { "type": "string" },
        "harness": text("Which coding agent"),
        "key": key,
    });
    let mut what = "Gives work to a coding agent. A `worker` does it and reports. A `task` is done once the \
                    user or their checks accept the work."
        .to_owned();
    if may_start_projects {
        kinds.push("project");
        what.push_str(" A `project` has a leader that splits a larger goal among workers.");
        if let Some(start) = start.as_object_mut() {
            start.insert("workers".into(), whole("For a project: the most at once"));
            start.insert("tokens".into(), whole("For a project: the most it may use"));
        }
    }
    what.push_str(" Returns a request to follow with `get_request`.");
    if let Some(start) = start.as_object_mut() {
        start.insert("kind".into(), json!({ "enum": kinds, "default": "worker" }));
    }
    vec![
        tool("start_work", &what, start, json!(["text"])),
        tool(
            "get_request",
            "How a request stands: its state, questions to you, the result, artifacts and pull requests. \
             Without an ID, lists the newest requests.",
            json!({
                "request": request,
                "wait_seconds": whole("Wait up to 50 s until it has ended or asks something"),
            }),
            json!([]),
        ),
        tool(
            "send_message",
            "Says more to the agent of an earlier request, which knows what was said before. Returns a new \
             request.",
            json!({ "request": request, "text": { "type": "string" }, "key": key }),
            json!(["request", "text"]),
        ),
        tool(
            "answer",
            "Answers a question of a request. Leave out `answer` to turn it down.",
            json!({
                "request": request, "question": { "type": "string" },
                "answer": { "type": "object", "description": "Fits the schema of the question" },
            }),
            json!(["request", "question"]),
        ),
        tool("stop_request", "Stops the work.", json!({ "request": request }), json!(["request"])),
        tool(
            "read_artifact",
            "Reads a file of an artifact, by default the main one.",
            json!({ "artifact": text("ID"), "version": { "type": "integer" }, "path": { "type": "string" } }),
            json!(["artifact"]),
        ),
        tool("get_options", "What you may use, and how much is left.", json!({}), json!([])),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    request: Option<OutsideRequestId>,
    #[serde(default)]
    wait_seconds: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Say {
    request: OutsideRequestId,
    text: String,
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    request: OutsideRequestId,
    question: RequestId,
    answer: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    request: OutsideRequestId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    artifact: huxflux_kernel::ArtifactId,
    version: Option<u32>,
    path: Option<String>,
}

fn read<T: for<'a> Deserialize<'a>>(arguments: Value) -> Result<T> {
    serde_json::from_value(arguments).map_err(|error| Error::invalid("invalid_arguments", error.to_string()))
}

/// Takes the key out, which isn't a part of the work.
fn taken(arguments: &mut Value, field: &str) -> Result<Option<String>> {
    match arguments.as_object_mut().and_then(|fields| fields.remove(field)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(Error::invalid("invalid_arguments", format!("`{field}` is a text."))),
    }
}

/// `None` if there is no such tool.
pub(crate) async fn call(
    desk: &Desk,
    me: ConnectionId,
    name: &str,
    mut arguments: Value,
    hops: u32,
) -> Result<Option<Given>> {
    let store = &desk.web.store;
    Ok(Some(match name {
        "start_work" => {
            let key = taken(&mut arguments, "key")?;
            let new = NewRequest { hops, ..read(arguments)? };
            if new.kind == Kind::Message {
                return Err(Error::invalid("invalid_arguments", "Use `send_message` for that."));
            }
            Given::Started(store.write(move |tx| ask(tx, me, &new, key.as_deref())).await?)
        }
        "send_message" => {
            let Say { request, text, key } = read(arguments)?;
            let sent = store.write(move |tx| {
                let to = Some(find(tx.connection(), me, request)?.agent);
                let new = NewRequest { kind: Kind::Message, text, to, hops, ..NewRequest::default() };
                ask(tx, me, &new, key.as_deref())
            });
            Given::Started(sent.await?)
        }
        "get_request" => {
            let Get { request, wait_seconds } = read(arguments)?;
            let patience = Duration::from_secs(wait_seconds.min(LONGEST_WAIT));
            Given::Answer(match request {
                Some(id) => shown(desk, me, id, patience).await?,
                None => newest(desk, me).await?,
            })
        }
        "answer" => {
            let Reply { request, question, answer: content } = read(arguments)?;
            store
                .write(move |tx| answer(tx, me, (request, question), content.as_ref(), &Voice::default()))
                .await?;
            Given::Answer(shown(desk, me, request, Duration::ZERO).await?)
        }
        "stop_request" => {
            let Stop { request } = read(arguments)?;
            store.write(move |tx| stop_request(tx, me, request)).await?;
            Given::Answer(shown(desk, me, request, Duration::ZERO).await?)
        }
        "read_artifact" => Given::Answer(file(desk, me, read(arguments)?).await?),
        "get_options" => Given::Answer(desk.read(me, move |connection| options(connection, me)).await?),
        _ => return Ok(None),
    }))
}

pub(crate) fn options(connection: &Connection, me: ConnectionId) -> Result<Value> {
    let rights = rights(connection, me)?;
    let used = tokens_of_connection(connection, me)?.new;
    let mut options = Choices::read(connection, &rights)?.described();
    if let Some(options) = options.as_object_mut() {
        options.insert("workers_at_once".into(), json!(rights.workers));
        options.insert("tokens_left".into(), json!(rights.tokens.saturating_sub(used)));
        options.insert("projects".into(), json!(rights.projects));
    }
    Ok(options)
}

async fn newest(desk: &Desk, me: ConnectionId) -> Result<Value> {
    let page = Page { limit: LISTED, ..Page::default() };
    let found = desk.read(me, move |connection| listed(connection, me, &page)).await?;
    Ok(json!({ "requests": found.iter().map(brief).collect::<Vec<_>>() }))
}

async fn shown(desk: &Desk, me: ConnectionId, id: OutsideRequestId, patience: Duration) -> Result<Value> {
    if !patience.is_zero() {
        let news = NewsOf::new(desk, me, Held::Answer)?;
        desk.settled(news, me, id, patience, |progress| progress.state != State::Working).await?;
    }
    desk.read(me, move |connection| whole(connection, &progress(connection, me, id)?)).await
}

fn brief(progress: &Progress) -> Value {
    let Progress { request, state, told, .. } = progress;
    let mut shown = json!({ "id": request.id, "kind": request.kind, "title": request.title, "state": state });
    if let (Some(waits_for), Some(shown)) = (&told.waits_for, shown.as_object_mut()) {
        shown.insert("waits_for".into(), json!(waits_for));
    }
    shown
}

/// Everything about a request, without fields that are empty.
pub(crate) fn whole(connection: &Connection, progress: &Progress) -> Result<Value> {
    let mut shown = brief(progress);
    let questions = progress.questions.iter();
    let questions: Vec<_> =
        questions.map(|one| json!({ "id": one.id, "text": one.text, "schema": one.schema })).collect();
    let made = made_for(connection, &progress.request)?.into_iter().map(|one| {
        let files: Vec<_> = one.files.iter().map(|file| file.path.as_str()).collect();
        json!({ "id": one.id, "version": one.version, "title": one.title, "kind": one.kind, "files": files })
    });
    let made: Vec<_> = made.collect();
    let pulls = pulls_for(connection, &progress.request)?;
    if let Some(shown) = shown.as_object_mut() {
        for (name, list) in
            [("questions", json!(questions)), ("artifacts", json!(made)), ("pulls", json!(pulls))]
        {
            if list.as_array().is_some_and(|list| !list.is_empty()) {
                shown.insert(name.into(), list);
            }
        }
        if let Some(result) = &progress.result {
            shown.insert("result".into(), json!(result));
        } else if let Some(said) = said_so_far(connection, progress)? {
            shown.insert("last_message".into(), json!(said));
        }
    }
    Ok(shown)
}

/// Of an agent that works in more than one turn.
fn said_so_far(
    connection: &Connection,
    Progress { request, state, .. }: &Progress,
) -> Result<Option<String>> {
    if state.has_ended() || request.message.is_some() {
        return Ok(None);
    }
    said_last(connection, request.agent)
}

/// The text of a file. Resources can hold the others.
async fn file(desk: &Desk, me: ConnectionId, asked: Open) -> Result<Value> {
    let files = desk.files.clone();
    let content = desk.read(me, move |connection| {
        let made = described(connection, Caller::Outside(me), asked.artifact, asked.version)?;
        let file = made.file(asked.path.as_deref())?;
        let mut bytes = file.content(&files)?;
        if let Err(end) =
            std::str::from_utf8(&bytes).map_err(|error| (error.valid_up_to(), error.error_len()))
        {
            // Without a length, a letter was cut in half at the end.
            let (valid, None) = end else {
                let text = "This is not text. Read it as a resource instead.";
                return Err(Error::invalid("not_text", text));
            };
            bytes.truncate(valid);
        }
        let content = String::from_utf8_lossy(&bytes);
        let mut shown = json!({ "path": file.path, "type": file.media_type, "content": content });
        if let Some(shown) = shown.as_object_mut().filter(|_| file.size > MOST_BYTES) {
            shown.insert("cut_after_bytes".into(), json!(MOST_BYTES));
        }
        Ok(shown)
    });
    content.await
}

/// The result of a tool, for programs and for models. Both read the same.
pub(crate) fn called(shown: &Value) -> Value {
    let failed = shown.get("state").and_then(Value::as_str) == Some("failed");
    json!({
        "content": [{ "type": "text", "text": shown.to_string() }],
        "structuredContent": shown,
        "isError": failed,
    })
}

pub(crate) fn refused(error: &Error) -> Value {
    json!({
        "content": [{ "type": "text", "text": error.message() }],
        "structuredContent": { "code": error.code(), "message": error.message() },
        "isError": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token is about four characters.
    #[test]
    fn the_tools_cost_less_than_eight_hundred_tokens() {
        for projects in [false, true] {
            let size: usize = definitions(projects).iter().map(|tool| tool.to_string().len()).sum();
            assert!(size < 3200, "{size} characters");
        }
        let start = |projects| definitions(projects)[0].to_string();
        assert!(start(true).contains("project") && !start(false).contains("project"));
    }

    #[test]
    fn the_key_is_no_part_of_the_work() {
        let mut arguments = json!({ "text": "x", "key": "k" });
        assert_eq!(taken(&mut arguments, "key").unwrap().as_deref(), Some("k"));
        assert_eq!(arguments, json!({ "text": "x" }));
        assert!(taken(&mut json!({ "key": 1 }), "key").is_err());
        let unknown = read::<NewRequest>(json!({ "text": "x", "access": "all" }));
        assert_eq!(unknown.unwrap_err().code(), "invalid_arguments");
    }
}
