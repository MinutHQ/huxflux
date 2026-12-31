//! Starts or continues a conversation in a program that has just started.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, atomic::AtomicU32},
    time::Duration,
};

use huxflux_kernel::{Error, Result, Token};
use serde_json::{Map, Value, json};

use crate::{acp_connection::Connection, acp_messages::Abilities, harness_definition::Harness};

/// The first start may download the program.
pub(crate) const START: Duration = Duration::from_mins(5);

/// The agent can't go on from that moment. The conversation has to be handed over instead.
const FORK_FAILED: &str = "fork_failed";
pub(crate) const SESSION_LOST: &str = "session_lost";

#[derive(Clone, Debug, Default)]
pub struct Start {
    pub folder: PathBuf,
    /// Others that it may read and change without asking, if the harness knows such folders.
    pub more_folders: Vec<PathBuf>,
    /// The conversation to continue.
    pub session: Option<String>,
    /// Go on from this moment of it, in a new conversation that has everything before. The old one stays as it is.
    pub fork_at: Option<String>,
    pub tools: Option<ToolServer>,
    /// For one question instead of a conversation, if the harness knows such sessions.
    pub for_question: bool,
    /// How to start the program with limits. Without this, it can do what the user can.
    pub launch: Option<Launch>,
    /// Gets the number of the process as soon as there is one.
    pub process: Option<Arc<AtomicU32>>,
}

/// Used in place of the harness's own program.
#[derive(Clone, Debug)]
pub struct Launch {
    pub program: String,
    pub arguments: Vec<String>,
    /// All of it. Nothing is inherited.
    pub environment: BTreeMap<String, String>,
}

/// An MCP server for this conversation.
#[derive(Clone, Debug)]
pub struct ToolServer {
    pub url: String,
    pub token: Token,
}

/// Returns the conversation's ID and its settings.
pub(crate) async fn open(
    connection: &Connection,
    harness: &Harness,
    abilities: Abilities,
    start: &Start,
) -> Result<(String, Value)> {
    // In the message and not on the command line, where every user of the machine could read the token.
    let servers: Vec<_> = start.tools.iter().filter(|_| abilities.mcp_http).map(described).collect();
    let mut params =
        Map::from_iter([("cwd".to_owned(), json!(start.folder)), ("mcpServers".to_owned(), json!(servers))]);
    if abilities.more_folders && !start.more_folders.is_empty() {
        params.insert("additionalDirectories".into(), json!(start.more_folders));
    }
    if start.for_question && !harness.questions.session.is_empty() {
        params.insert("_meta".into(), json!(harness.questions.session));
    }
    let Some(session) = &start.session else {
        return begin(connection, "session/new", params).await;
    };
    if let Some(cursor) = &start.fork_at {
        if !abilities.fork {
            return Err(Error::conflict(FORK_FAILED, "This agent can't go on from an earlier moment."));
        }
        params.insert("sessionId".into(), session.as_str().into());
        params.insert("cursorId".into(), cursor.as_str().into());
        return begin(connection, "session/fork", params).await.map_err(|error| match error.code() {
            "harness_failed" => Error::conflict(FORK_FAILED, error.message()),
            _ => error,
        });
    }
    let method = abilities
        .continue_with
        .ok_or_else(|| Error::conflict(SESSION_LOST, "This agent can't continue an earlier conversation."))?;
    params.insert("sessionId".into(), session.as_str().into());
    let mut answer =
        connection.request(method, params.into(), START).await.map_err(|error| match error.code() {
            "harness_failed" => Error::conflict(SESSION_LOST, error.message()),
            _ => error,
        })?;
    Ok((session.clone(), take_settings(&mut answer)))
}

async fn begin(connection: &Connection, method: &str, params: Map<String, Value>) -> Result<(String, Value)> {
    let mut answer = connection.request(method, params.into(), START).await?;
    let id = answer.get("sessionId").and_then(Value::as_str).map(ToOwned::to_owned);
    let id = id.ok_or_else(|| Error::conflict("harness_failed", "The agent did not start a session."))?;
    Ok((id, take_settings(&mut answer)))
}

fn described(server: &ToolServer) -> Value {
    let token = json!({ "name": "Authorization", "value": format!("Bearer {}", server.token.reveal()) });
    json!({ "type": "http", "name": "huxflux", "url": server.url, "headers": [token] })
}

fn take_settings(answer: &mut Value) -> Value {
    answer.get_mut("configOptions").map_or_else(|| json!([]), Value::take)
}
