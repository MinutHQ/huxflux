//! The parts of MCP that a server with only tools needs. Pure: no HTTP and no database.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::tools_model::{Definition, Told};

/// Clients send it with every request.
const VERSION: &str = "2026-07-28";
/// Their clients open a session first. This server keeps none, so nothing is lost when it restarts.
const OLD_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const INVALID_JSON: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const UNKNOWN_METHOD: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    Discover,
    Initialize { version: &'static str },
    Ping,
    List,
    Call { name: String, arguments: Value },
}

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    pub(crate) id: Value,
    pub(crate) asked: Asked,
    is_new: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Refusal {
    pub(crate) status: u16,
    pub(crate) body: Value,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// `None` for a message that expects no answer.
pub(crate) fn read<'a>(
    body: &[u8],
    header: impl Fn(&str) -> Option<&'a str>,
) -> Result<Option<Request>, Refusal> {
    let refuse = |id: &Value, code, text: &str| refusal(400, id, code, text, None);
    let value: Value =
        serde_json::from_slice(body).map_err(|_| refuse(&Value::Null, INVALID_JSON, "This is not JSON."))?;
    let Message { id, method, mut params } = serde_json::from_value(value)
        .map_err(|_| refuse(&Value::Null, INVALID_REQUEST, "Send one JSON-RPC message."))?;
    let (Some(id), Some(method)) = (id, method) else { return Ok(None) };

    let version = params.pointer("/_meta/io.modelcontextprotocol~1protocolVersion").and_then(Value::as_str);
    let is_new = version.is_some() || method == "server/discover";
    if let Some(version) = version.filter(|version| *version != VERSION) {
        let data = json!({ "supported": supported(), "requested": version });
        return Err(refusal(400, &id, UNSUPPORTED_VERSION, "Unsupported protocol version", Some(data)));
    }
    if is_new {
        let name = params.get("name").and_then(Value::as_str);
        let same = |field, value: Option<&str>| header(field).is_none_or(|header| Some(header) == value);
        let versions_fit = same("mcp-protocol-version", version.or(Some(VERSION)));
        if !versions_fit || !same("mcp-method", Some(&method)) || !same("mcp-name", name) {
            return Err(refuse(&id, HEADER_MISMATCH, "The headers don't fit the message."));
        }
    }
    let asked = match method.as_str() {
        "server/discover" => Asked::Discover,
        "initialize" => {
            let wanted = params.get("protocolVersion").and_then(Value::as_str);
            let known = OLD_VERSIONS.into_iter().find(|version| Some(*version) == wanted);
            Asked::Initialize { version: known.unwrap_or(OLD_VERSIONS[0]) }
        }
        "ping" => Asked::Ping,
        "tools/list" => Asked::List,
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str).map(ToOwned::to_owned) else {
                return Err(refuse(&id, INVALID_PARAMS, "Say which tool to call."));
            };
            let arguments = params.get_mut("arguments").map_or_else(|| json!({}), Value::take);
            Asked::Call { name, arguments }
        }
        _ => {
            // For an older client, 404 would mean that its session is gone.
            let status = if is_new { 404 } else { 200 };
            return Err(refusal(status, &id, UNKNOWN_METHOD, "Method not found", None));
        }
    };
    Ok(Some(Request { id, asked, is_new }))
}

impl Request {
    pub(crate) fn unknown_tool(&self, text: &str) -> Refusal {
        refusal(if self.is_new { 400 } else { 200 }, &self.id, INVALID_PARAMS, text, None)
    }
}

fn refusal(status: u16, id: &Value, code: i64, text: &str, data: Option<Value>) -> Refusal {
    let mut error = json!({ "code": code, "message": text });
    if let (Some(data), Some(error)) = (data, error.as_object_mut()) {
        error.insert("data".into(), data);
    }
    Refusal { status, body: json!({ "jsonrpc": "2.0", "id": id, "error": error }) }
}

fn supported() -> Vec<&'static str> {
    [VERSION].into_iter().chain(OLD_VERSIONS).collect()
}

/// `result` with what every answer has.
pub(crate) fn answer(id: &Value, mut result: Value) -> Value {
    if let Some(fields) = result.as_object_mut() {
        fields.insert("resultType".into(), json!("complete"));
        let server = json!({ "name": "huxflux", "version": env!("CARGO_PKG_VERSION") });
        if let Some(meta) = fields.entry("_meta").or_insert_with(|| json!({})).as_object_mut() {
            meta.insert("io.modelcontextprotocol/serverInfo".into(), server);
        }
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub(crate) fn discovered() -> Value {
    json!({ "supportedVersions": supported(), "capabilities": { "tools": {} }, "ttlMs": 0, "cacheScope": "private" })
}

/// Has no `instructions`, because they would be added to every conversation.
pub(crate) fn initialized(version: &str) -> Value {
    let server = json!({ "name": "huxflux", "version": env!("CARGO_PKG_VERSION") });
    json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": server })
}

pub(crate) fn listed<'a>(tools: impl Iterator<Item = &'a Definition>) -> Value {
    let tools: Vec<_> = tools.map(Definition::described).collect();
    json!({ "tools": tools, "ttlMs": 0, "cacheScope": "private" })
}

/// Programs find what a call waits for in `_meta`. The agent reads only the text.
pub(crate) fn called(answer: &Told) -> Value {
    let mut result =
        json!({ "content": [{ "type": "text", "text": answer.text }], "isError": answer.is_error });
    if let (Some(waiting_for), Some(fields)) = (&answer.waiting_for, result.as_object_mut()) {
        fields.insert("_meta".into(), json!({ "huxflux/waiting_for": waiting_for }));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(
        method: &str,
        version: Option<&str>,
        mut params: Value,
        headers: &[(&str, &str)],
    ) -> Result<Asked, (u16, i64)> {
        if let Some(version) = version {
            params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": version });
        }
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
        let header = |name: &str| headers.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
        match read(body.as_bytes(), header) {
            Ok(request) => {
                let request = request.unwrap();
                assert_eq!(request.id, json!(7));
                Ok(request.asked)
            }
            Err(refusal) => {
                assert_eq!(refusal.body["id"], json!(7));
                Err((refusal.status, refusal.body["error"]["code"].as_i64().unwrap()))
            }
        }
    }

    #[test]
    fn old_clients_open_a_session_and_get_a_version_they_know() {
        for (wanted, given) in
            [("2025-06-18", "2025-06-18"), ("2025-11-25", "2025-11-25"), ("1999", "2025-11-25")]
        {
            let params = json!({ "protocolVersion": wanted });
            assert_eq!(ask("initialize", None, params, &[]), Ok(Asked::Initialize { version: given }));
        }
        assert_eq!(
            ask("tools/list", None, json!({}), &[("mcp-protocol-version", "2025-11-25")]),
            Ok(Asked::List)
        );
        assert_eq!(ask("ping", None, json!({}), &[]), Ok(Asked::Ping));
        assert_eq!(ask("resources/list", None, json!({}), &[]), Err((200, UNKNOWN_METHOD)));
    }

    #[test]
    fn new_clients_send_their_version_each_time() {
        let new = Some(VERSION);
        assert_eq!(
            ask("server/discover", new, json!({}), &[("mcp-protocol-version", VERSION)]),
            Ok(Asked::Discover)
        );
        let call = json!({ "name": "knock", "arguments": { "at": "door" } });
        let fits = [("mcp-method", "tools/call"), ("mcp-name", "knock")];
        let called = Asked::Call { name: "knock".into(), arguments: json!({ "at": "door" }) };
        assert_eq!(ask("tools/call", new, call.clone(), &fits), Ok(called));
        for wrong in
            [("mcp-method", "tools/list"), ("mcp-name", "enter"), ("mcp-protocol-version", "2025-11-25")]
        {
            assert_eq!(
                ask("tools/call", new, call.clone(), &[wrong]),
                Err((400, HEADER_MISMATCH)),
                "{wrong:?}"
            );
        }
        assert_eq!(ask("tools/list", Some("2099-01-01"), json!({}), &[]), Err((400, UNSUPPORTED_VERSION)));
        assert_eq!(ask("resources/list", new, json!({}), &[]), Err((404, UNKNOWN_METHOD)));
        assert_eq!(ask("tools/call", new, json!({}), &[]), Err((400, INVALID_PARAMS)));
    }

    #[test]
    fn what_is_not_a_request_gets_no_answer_or_an_error() {
        let nothing = |_: &str| None;
        assert_eq!(read(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, nothing), Ok(None));
        for (body, code) in [("{", INVALID_JSON), ("[]", INVALID_REQUEST), ("7", INVALID_REQUEST)] {
            assert_eq!(
                read(body.as_bytes(), nothing).unwrap_err().body["error"]["code"],
                json!(code),
                "{body}"
            );
        }
    }
}
