use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header::WWW_AUTHENTICATE},
    response::{IntoResponse, Response},
};
use huxflux_access::{OutsideAgent, authenticate_connection, bearer};
use huxflux_kernel::{Error, ErrorKind, OutsideRequestId, Result};
use huxflux_tools::{McpHeaders, McpRefusal, McpRequest};
use huxflux_web::Failed;
use serde_json::{Value, json};

use crate::{
    commands::stop_request::stop_request,
    connections_follow::Desk,
    connections_mcp_events::{self as events, EVENTS},
    connections_mcp_listen::listen,
    connections_mcp_resources as resources,
    connections_mcp_tasks::{self as tasks, TASKS},
    connections_mcp_tools::{self as tools, Given},
    connections_queries::progress,
};

/// The client didn't say that it knows the extension that a method belongs to.
const MISSING_CAPABILITY: i64 = -32021;
const NOT_FOUND: i64 = -32602;
const HOPS: &str = "/_meta/huxflux~1hops";

/// Who has this key. Checked for every request, because the key can be taken back at any time.
pub(crate) async fn enter(desk: &Desk, headers: &HeaderMap) -> Result<OutsideAgent> {
    let token = bearer(headers)?.to_owned();
    desk.web.store.read(move |connection| authenticate_connection(connection, &token)).await
}

/// Tells a client that a key belongs in the header.
pub(crate) fn refuse(error: Error) -> Response {
    let is_unknown = error.kind() == ErrorKind::Unauthenticated;
    let mut response = Failed(error).into_response();
    if is_unknown {
        response.headers_mut().insert(WWW_AUTHENTICATE, axum::http::HeaderValue::from_static("Bearer"));
    }
    response
}

pub(crate) async fn serve(State(desk): State<Desk>, headers: HeaderMap, body: Bytes) -> Response {
    let me = match enter(&desk, &headers).await {
        Ok(me) => me,
        Err(error) => return refuse(error),
    };
    let header = |name: &str| headers.get(name)?.to_str().ok();
    let request = match McpRequest::read(&body, header, McpHeaders::Needed) {
        Ok(Some(request)) => request,
        Ok(None) => return StatusCode::ACCEPTED.into_response(),
        Err(refusal) => return refusal.into_response(),
    };
    answer(&desk, &me, &request).await.unwrap_or_else(IntoResponse::into_response)
}

fn capabilities() -> Value {
    json!({ "tools": {}, "resources": {}, "extensions": { TASKS: {}, EVENTS: {} } })
}

pub(crate) fn declares(request: &McpRequest, extension: &str) -> bool {
    let declared = request.params.pointer("/_meta/io.modelcontextprotocol~1clientCapabilities/extensions");
    declared.is_some_and(|all| all.get(extension).is_some())
}

pub(crate) fn needs(request: &McpRequest, extension: &str) -> Result<(), McpRefusal> {
    if declares(request, extension) {
        return Ok(());
    }
    let data = json!({ "requiredCapabilities": { "extensions": { extension: {} } } });
    Err(request.refuse(
        MISSING_CAPABILITY,
        "Say in your capabilities that you know this extension.",
        Some(data),
    ))
}

pub(crate) fn failed(request: &McpRequest, error: &Error) -> McpRefusal {
    if error.kind() == ErrorKind::Internal {
        tracing::error!("an outside agent's request failed: {error}");
    }
    request.refuse(NOT_FOUND, error.message(), Some(json!({ "code": error.code() })))
}

async fn answer(desk: &Desk, me: &OutsideAgent, request: &McpRequest) -> Result<Response, McpRefusal> {
    let result = match request.method.as_str() {
        "server/discover" => McpRequest::discovered(&capabilities()),
        "initialize" => request.initialized(&capabilities()),
        "ping" => json!({}),
        "tools/list" => json!({
            "tools": tools::definitions(me.rights.projects), "ttlMs": 0, "cacheScope": "private",
        }),
        "tools/call" => call(desk, me, request).await?,
        "resources/templates/list" => {
            json!({ "resourceTemplates": [], "ttlMs": 0, "cacheScope": "private" })
        }
        "resources/list" => resources::listed(desk, me.id).await.map_err(|error| failed(request, &error))?,
        "resources/read" => {
            let uri = text(request, "uri")?.to_owned();
            resources::read(desk, me.id, uri).await.map_err(|error| failed(request, &error))?
        }
        "tasks/get" | "tasks/update" | "tasks/cancel" => {
            needs(request, TASKS)?;
            task(desk, me, request).await?
        }
        "subscriptions/listen" => return listen(desk, me.id, request).await,
        method if method.starts_with("events/") => return events::serve(desk, me, request).await,
        _ => return Err(request.unknown_method()),
    };
    Ok(Json(request.answer(result)).into_response())
}

pub(crate) fn text<'a>(request: &'a McpRequest, field: &str) -> Result<&'a str, McpRefusal> {
    let found = request.params.get(field).and_then(Value::as_str);
    found.ok_or_else(|| request.invalid(&format!("`{field}` is missing.")))
}

async fn call(desk: &Desk, me: &OutsideAgent, request: &McpRequest) -> Result<Value, McpRefusal> {
    let name = text(request, "name")?;
    let arguments = request.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let hops = request.params.pointer(HOPS).and_then(Value::as_u64).unwrap_or_default();
    let hops = u32::try_from(hops).unwrap_or(u32::MAX);
    let given = match tools::call(desk, me.id, name, arguments, hops).await {
        Ok(Some(given)) => given,
        Ok(None) => return Err(request.invalid("There is no such tool.")),
        Err(error) => {
            if error.kind() == ErrorKind::Internal {
                tracing::error!("an outside agent's call failed: {error}");
            }
            return Ok(tools::refused(&error));
        }
    };
    let id = match given {
        Given::Answer(answer) => return Ok(tools::called(&answer)),
        Given::Started(id) => id,
    };
    let (owner, as_task) = (me.id, declares(request, TASKS));
    let shown = desk.read(owner, move |connection| {
        let progress = progress(connection, owner, id)?;
        if as_task {
            Ok(tasks::started(&progress))
        } else {
            Ok(tools::called(&tools::whole(connection, &progress)?))
        }
    });
    shown.await.map_err(|error| failed(request, &error))
}

async fn task(desk: &Desk, me: &OutsideAgent, request: &McpRequest) -> Result<Value, McpRefusal> {
    let me = me.id;
    let id: OutsideRequestId =
        text(request, "taskId")?.parse().map_err(|_| request.invalid("You have no such request."))?;
    let store = &desk.web.store;
    let done = match request.method.as_str() {
        "tasks/get" => desk.read(me, move |connection| tasks::get(connection, me, id)).await,
        "tasks/update" => {
            let answers = request.params.get("inputResponses").cloned().unwrap_or_default();
            store.write(move |tx| tasks::update(tx, me, id, &answers)).await.map(|()| json!({}))
        }
        _ => store.write(move |tx| stop_request(tx, me, id)).await.map(|()| json!({})),
    };
    done.map_err(|error| failed(request, &error))
}
