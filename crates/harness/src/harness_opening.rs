//! Starts or continues a conversation in a program that has just started.

use std::{path::PathBuf, time::Duration};

use huxflux_kernel::{Error, Result, Token};
use serde_json::{Map, Value, json};

use crate::{acp_connection::Connection, acp_messages::Abilities, harness_definition::Harness};

/// The first start may download the program.
pub(crate) const START: Duration = Duration::from_mins(5);

#[derive(Clone, Debug, Default)]
pub struct Start {
    pub folder: PathBuf,
    /// Others that it may read and change without asking, if the harness knows such folders.
    pub more_folders: Vec<PathBuf>,
    /// The conversation to continue.
    pub session: Option<String>,
    pub tools: Option<ToolServer>,
    /// For one question instead of a conversation, if the harness knows such sessions.
    pub for_question: bool,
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
        let mut answer = connection.request("session/new", params.into(), START).await?;
        let id = answer.get("sessionId").and_then(Value::as_str).map(ToOwned::to_owned);
        let id = id.ok_or_else(|| Error::conflict("harness_failed", "The agent did not start a session."))?;
        return Ok((id, take_settings(&mut answer)));
    };
    let method = abilities.continue_with.ok_or_else(|| {
        Error::conflict("session_lost", "This agent can't continue an earlier conversation.")
    })?;
    params.insert("sessionId".into(), session.as_str().into());
    let mut answer =
        connection.request(method, params.into(), START).await.map_err(|error| match error.code() {
            "harness_failed" => Error::conflict("session_lost", error.message()),
            _ => error,
        })?;
    Ok((session.clone(), take_settings(&mut answer)))
}

fn described(server: &ToolServer) -> Value {
    let token = json!({ "name": "Authorization", "value": format!("Bearer {}", server.token.reveal()) });
    json!({ "type": "http", "name": "huxflux", "url": server.url, "headers": [token] })
}

fn take_settings(answer: &mut Value) -> Value {
    answer.get_mut("configOptions").map_or_else(|| json!([]), Value::take)
}
