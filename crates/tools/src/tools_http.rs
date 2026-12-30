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
use huxflux_web::{Failed, Web};
use serde_json::Value;

use crate::{
    commands::{call_tool::call_tool, prepare_call::prepare_call},
    tools_mcp::{self, Asked, Refusal, Request},
    tools_model::{Told, explain},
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

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_REQUEST);
        (status, Json(self.body)).into_response()
    }
}

async fn serve(web: Web, tools: Arc<Tools>, headers: &HeaderMap, body: &[u8]) -> Result<Response, Failed> {
    let token = bearer(headers)?.to_owned();
    let identity = {
        let (tools, token) = (Arc::clone(&tools), token.clone());
        web.store.read(move |connection| authenticate(connection, &tools, &token)).await?
    };
    let request = match tools_mcp::read(body, |name| headers.get(name)?.to_str().ok()) {
        Ok(Some(request)) => request,
        Ok(None) => return Ok(StatusCode::ACCEPTED.into_response()),
        Err(refusal) => return Ok(refusal.into_response()),
    };
    let result = match &request.asked {
        Asked::Discover => tools_mcp::discovered(),
        Asked::Initialize { version } => tools_mcp::initialized(version),
        Asked::Ping => Value::Object(serde_json::Map::new()),
        Asked::List => {
            let off = web.store.read(tools_store::off).await?;
            tools_mcp::listed(tools.definitions(identity.role).filter(|tool| !off.contains(&tool.name)))
        }
        Asked::Call { name, arguments } => {
            return call(web, tools, token, &request, name.clone(), arguments.clone()).await;
        }
    };
    Ok(Json(tools_mcp::answer(&request.id, result)).into_response())
}

async fn call(
    web: Web,
    tools: Arc<Tools>,
    token: String,
    request: &Request,
    name: String,
    arguments: Value,
) -> Result<Response, Failed> {
    let done = async {
        let arguments = prepare_call(&web.store, &tools, &token, &name, arguments).await?;
        web.store.write(move |tx| call_tool(tx, &tools, &token, &name, arguments)).await
    };
    let done = done.await;
    let told = match done {
        Ok(result) => explain(result),
        Err(error) if error.kind() == ErrorKind::Unauthenticated => return Err(error.into()),
        Err(error) if error.code() == "unknown_tool" => {
            return Ok(request.unknown_tool(error.message()).into_response());
        }
        Err(error) => {
            if error.kind() == ErrorKind::Internal {
                tracing::error!("a tool failed: {error}");
            }
            Told { text: error.message().to_owned(), is_error: true, waiting_for: None }
        }
    };
    Ok(Json(tools_mcp::answer(&request.id, tools_mcp::called(&told))).into_response())
}
