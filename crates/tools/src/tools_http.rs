use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use huxflux_access::bearer;
use huxflux_kernel::{ErrorKind, Result};
use huxflux_policy::Attempted;
use huxflux_web::{Failed, Web};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    commands::{call_added_tool::call_added_tool, call_tool::call_tool, prepare_call::prepare_call},
    tools_added::nobody_answers,
    tools_envelope::{McpHeaders, McpRefusal, McpRequest},
    tools_mcp::{self, Asked},
    tools_model::{Definition, Identity, Told, explain},
    tools_queries::authenticate,
    tools_registry::Tools,
    tools_store,
};

/// `/v1/mcp`, where the hub's agents call their tools with their own token.
pub fn routes(tools: Arc<Tools>) -> Router<Web> {
    let serve = async move |State(web): State<Web>, headers: HeaderMap, body: Bytes| {
        serve(web, tools, &headers, &body).await
    };
    // Some clients ask for a stream of news or end their session. MCP wants exactly this answer without them.
    let none = async || StatusCode::METHOD_NOT_ALLOWED;
    Router::new().route("/v1/mcp", post(serve).fallback(none))
}

impl IntoResponse for McpRefusal {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_REQUEST);
        (status, Json(self.body)).into_response()
    }
}

async fn serve(web: Web, tools: Arc<Tools>, headers: &HeaderMap, body: &[u8]) -> Result<Response, Failed> {
    let token = bearer(headers)?.to_owned();
    let listed = {
        let (tools, token) = (Arc::clone(&tools), token.clone());
        web.store.read(move |connection| described(connection, &tools, &token)).await?
    };
    let header = |name: &str| headers.get(name)?.to_str().ok();
    let request = match McpRequest::read(body, header, McpHeaders::Checked) {
        Ok(Some(request)) => request,
        Ok(None) => return Ok(StatusCode::ACCEPTED.into_response()),
        Err(refusal) => return Ok(refusal.into_response()),
    };
    let result = match tools_mcp::asked(&request) {
        Err(refusal) => return Ok(refusal.into_response()),
        Ok(Asked::Discover) => McpRequest::discovered(&tools_mcp::capabilities()),
        Ok(Asked::Initialize) => request.initialized(&tools_mcp::capabilities()),
        Ok(Asked::Ping) => Value::Object(serde_json::Map::new()),
        Ok(Asked::List) => tools_mcp::listed(&listed),
        Ok(Asked::Call { name, arguments }) => {
            return call(web, tools, token, &request, name, arguments).await;
        }
    };
    Ok(Json(request.answer(result)).into_response())
}

/// The hub's own first, so that the start of a conversation stays the same when others are added.
fn described(connection: &Connection, tools: &Tools, token: &str) -> Result<Vec<Value>> {
    let Identity { subject, role } = authenticate(connection, tools, token)?;
    let added = tools_store::added(connection, role, subject.project)?;
    let off = tools_store::off(connection)?;
    let own = tools.definitions(role).filter(|tool| !off.contains(&tool.name)).map(Definition::described);
    Ok(own.chain(added.iter().map(|(_, tool)| tool.described())).collect())
}

/// An added tool is allowed first and answers later, because the database can't wait for it.
async fn run(
    web: &Web,
    tools: Arc<Tools>,
    token: String,
    name: String,
    arguments: Value,
) -> Result<Attempted<String>> {
    if tools.has(&name) {
        let arguments = prepare_call(&web.store, &tools, &token, &name, arguments).await?;
        return web.store.write(move |tx| call_tool(tx, &tools, &token, &name, arguments)).await;
    }
    let outside = tools.outside.clone();
    let allowed = web.store.write(move |tx| call_added_tool(tx, &tools, &token, &name, arguments)).await?;
    match (allowed, outside) {
        (Attempted::NotAllowed(decision), _) => Ok(Attempted::NotAllowed(decision)),
        (Attempted::Done(call), Some(outside)) => outside.answer(call).await.map(Attempted::Done),
        (Attempted::Done(_), None) => Err(nobody_answers()),
    }
}

async fn call(
    web: Web,
    tools: Arc<Tools>,
    token: String,
    request: &McpRequest,
    name: String,
    arguments: Value,
) -> Result<Response, Failed> {
    let told = match run(&web, tools, token, name, arguments).await {
        Ok(result) => explain(result),
        Err(error) if error.kind() == ErrorKind::Unauthenticated => return Err(error.into()),
        Err(error) if error.code() == "unknown_tool" => {
            return Ok(request.invalid(error.message()).into_response());
        }
        Err(error) => {
            if error.kind() == ErrorKind::Internal {
                tracing::error!("a tool failed: {error}");
            }
            Told { text: error.message().to_owned(), is_error: true, waiting_for: None }
        }
    };
    Ok(Json(request.answer(tools_mcp::called(&told))).into_response())
}
