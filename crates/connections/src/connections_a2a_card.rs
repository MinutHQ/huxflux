use axum::{
    http::{HeaderMap, HeaderValue, header::CACHE_CONTROL},
    response::{IntoResponse, Response},
};
use huxflux_access::{Rights, SCOPE, origin};
use huxflux_kernel::{Result, is_protected};
use rusqlite::Connection;
use serde_json::{Value, json};
use url::Url;

use crate::connections_places::Choices;

pub(crate) const VERSION: &str = "1.0";

/// Either a key, or signing in where nobody else can read along. Both end in the same kind of connection.
fn ways_in(origin: &str) -> (Value, Value) {
    let key = json!({ "httpAuthSecurityScheme": {
        "scheme": "Bearer", "description": "A key that the user of this hub made for you",
    }});
    let with_key = json!({ "schemes": { "key": { "list": [] } } });
    if !Url::parse(origin).is_ok_and(|origin| is_protected(&origin)) {
        return (json!({ "key": key }), json!([with_key]));
    }
    let connect = json!({ "oauth2SecurityScheme": {
        "description": "The user of this hub allows it in their app",
        "flows": { "authorizationCode": {
            "authorizationUrl": format!("{origin}/oauth/authorize"),
            "tokenUrl": format!("{origin}/oauth/token"),
            "refreshUrl": format!("{origin}/oauth/token"),
            "scopes": { SCOPE: "Start chats and work, within what the user allows" },
            "pkceRequired": true,
        }},
        "oauth2MetadataUrl": format!("{origin}/.well-known/oauth-authorization-server"),
    }});
    let with_connect = json!({ "schemes": { "connect": { "list": [SCOPE] } } });
    (json!({ "key": key, "connect": connect }), json!([with_key, with_connect]))
}

fn card(headers: &HeaderMap, description: &str, skills: &Value) -> Value {
    let origin = origin(headers);
    let (schemes, ways) = ways_in(&origin);
    json!({
        "name": "Huxflux",
        "description": description,
        "version": env!("CARGO_PKG_VERSION"),
        "supportedInterfaces": [
            { "url": format!("{origin}/a2a"), "protocolBinding": "HTTP+JSON", "protocolVersion": VERSION },
        ],
        "capabilities": { "streaming": true, "pushNotifications": true, "extendedAgentCard": true },
        "securitySchemes": schemes,
        "securityRequirements": ways,
        "defaultInputModes": ["text/plain", "application/json"],
        "defaultOutputModes": ["text/plain", "application/json"],
        "skills": skills,
    })
}

fn skill(id: &str, name: &str, description: &str) -> Value {
    json!({ "id": id, "name": name, "description": description, "tags": ["coding"] })
}

/// For anyone, so it says nothing about whose hub this is or what is on it.
pub(crate) async fn public(headers: HeaderMap) -> Response {
    let work = skill("work", "Work on code", "Gives work to coding agents. Sign in to see where.");
    let mut response =
        axum::Json(card(&headers, "Coding agents that work for you.", &json!([work]))).into_response();
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    response
}

/// What this connection may ask for.
pub(crate) fn own(connection: &Connection, rights: &Rights, headers: &HeaderMap) -> Result<Value> {
    let places = Choices::read(connection, rights)?.described();
    let how = format!(
        "Say what to do in text. `metadata` can choose with `huxflux/title`, `huxflux/repository`, \
         `huxflux/machine` and `huxflux/harness`, from: {places}"
    );
    let with = |kind: &str, what: &str| format!("{what} Set `huxflux/kind` to `{kind}`.");
    let mut skills = vec![
        skill("worker", "Give work", "A coding agent does it and reports."),
        skill(
            "task",
            "Give a task",
            &with("task", "It is done once the user or their checks accept the work."),
        ),
    ];
    if rights.projects {
        let what =
            "A leader splits a larger goal among workers. Needs `huxflux/workers` and `huxflux/tokens`.";
        skills.push(skill("project", "Start a project", &with("project", what)));
    }
    Ok(card(headers, &how, &json!(skills)))
}
