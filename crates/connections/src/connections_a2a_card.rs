use axum::{
    http::{
        HeaderMap, HeaderValue,
        header::{CACHE_CONTROL, HOST},
        uri::Authority,
    },
    response::{IntoResponse, Response},
};
use huxflux_access::Rights;
use huxflux_kernel::Result;
use huxflux_links::EXTENSION;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::connections_places::Choices;

pub(crate) const VERSION: &str = "1.0";

/// Where the caller reached this hub. A hub doesn't know its own address, because a proxy can be in front.
fn address(headers: &HeaderMap) -> String {
    let text = |name: &str| headers.get(name)?.to_str().ok();
    let host = text(HOST.as_str()).and_then(|host| host.parse::<Authority>().ok());
    let host = host.map_or_else(|| "localhost".to_owned(), |host| host.to_string());
    let is_protected = text("x-forwarded-proto") == Some("https");
    format!("{}://{host}/a2a", if is_protected { "https" } else { "http" })
}

fn card(headers: &HeaderMap, description: &str, skills: &Value) -> Value {
    json!({
        "name": "Huxflux",
        "description": description,
        "version": env!("CARGO_PKG_VERSION"),
        "supportedInterfaces": [
            { "url": address(headers), "protocolBinding": "HTTP+JSON", "protocolVersion": VERSION },
        ],
        "capabilities": { "streaming": true, "pushNotifications": true, "extendedAgentCard": true, "extensions": [{
            "uri": EXTENSION, "required": false,
            "description": "Who wrote a message, and who it is for. Bots of a linked system have to say it.",
        }]},
        "securitySchemes": { "key": { "httpAuthSecurityScheme": {
            "scheme": "Bearer", "description": "A key that the user of this hub made for you",
        }}},
        "securityRequirements": [{ "schemes": { "key": { "list": [] } } }],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_where_the_caller_came_from() {
        let mut headers = HeaderMap::new();
        assert_eq!(address(&headers), "http://localhost/a2a");
        headers.insert(HOST, HeaderValue::from_static("hub.example.com:8443"));
        assert_eq!(address(&headers), "http://hub.example.com:8443/a2a");
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert_eq!(address(&headers), "https://hub.example.com:8443/a2a");
        headers.insert(HOST, HeaderValue::from_static("a/b?c"));
        assert_eq!(address(&headers), "https://localhost/a2a");
    }
}
