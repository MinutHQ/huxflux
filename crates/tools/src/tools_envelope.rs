//! What every message of MCP has: its form, its version and its headers. Pure.

use std::borrow::Cow;

use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

/// Clients send it with every request.
const VERSION: &str = "2026-07-28";
/// Their clients open a session first. This server keeps none, so nothing is lost when it restarts.
const OLD_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const INVALID_JSON: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const UNKNOWN_METHOD: i64 = -32601;
pub(crate) const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

/// A request that was understood, whatever its method is.
#[derive(Clone, Debug, PartialEq)]
pub struct McpRequest {
    pub id: Value,
    pub method: String,
    pub params: Value,
    is_new: bool,
}

/// An error of the protocol, with its HTTP status.
#[derive(Clone, Debug, PartialEq)]
pub struct McpRefusal {
    pub(crate) status: u16,
    pub(crate) body: Value,
}

/// Whether a client of the newest version has to send the headers that repeat what the message says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpHeaders {
    /// As the protocol wants it.
    Needed,
    /// For our own agents, whose programs we didn't choose.
    Checked,
}

#[derive(Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// The field that `Mcp-Name` repeats.
fn named_by(method: &str) -> &'static str {
    match method {
        "resources/read" => "uri",
        _ if method.starts_with("tasks/") => "taskId",
        _ => "name",
    }
}

/// A name with other letters than those of a header arrives as `=?base64?…?=`.
fn decoded(header: &str) -> Option<Cow<'_, str>> {
    let Some(inner) = header.strip_prefix("=?base64?").and_then(|rest| rest.strip_suffix("?=")) else {
        return Some(header.into());
    };
    String::from_utf8(BASE64_STANDARD.decode(inner).ok()?).ok().map(Cow::Owned)
}

impl McpRequest {
    /// `None` for a message that expects no answer.
    pub fn read<'a>(
        body: &[u8],
        header: impl Fn(&str) -> Option<&'a str>,
        headers: McpHeaders,
    ) -> Result<Option<Self>, McpRefusal> {
        let refuse = |id: &Value, code, text: &str| refusal(400, id, code, text, None);
        let value: Value = serde_json::from_slice(body)
            .map_err(|_| refuse(&Value::Null, INVALID_JSON, "This is not JSON."))?;
        let Message { id, method, params } = serde_json::from_value(value)
            .map_err(|_| refuse(&Value::Null, INVALID_REQUEST, "Send one JSON-RPC message."))?;
        let (Some(id), Some(method)) = (id, method) else { return Ok(None) };

        let version =
            params.pointer("/_meta/io.modelcontextprotocol~1protocolVersion").and_then(Value::as_str);
        let is_new = version.is_some() || method == "server/discover";
        if let Some(version) = version.filter(|version| *version != VERSION) {
            let data = json!({ "supported": supported(), "requested": version });
            let text = "Unsupported protocol version";
            return Err(refusal(400, &id, UNSUPPORTED_VERSION, text, Some(data)));
        }
        if is_new {
            let name = params.get(named_by(&method)).and_then(Value::as_str);
            let fits = |field, value: Option<&str>| match header(field) {
                Some(header) => decoded(header).as_deref() == value,
                None => headers == McpHeaders::Checked || value.is_none(),
            };
            if !fits("mcp-protocol-version", version.or(Some(VERSION)))
                || !fits("mcp-method", Some(&method))
                || !fits("mcp-name", name)
            {
                return Err(refuse(&id, HEADER_MISMATCH, "The headers don't fit the message."));
            }
        }
        Ok(Some(Self { id, method, params, is_new }))
    }

    /// Something is wrong with what was asked. Older clients get every answer with status 200.
    pub fn refuse(&self, code: i64, text: &str, data: Option<Value>) -> McpRefusal {
        refusal(if self.is_new { 400 } else { 200 }, &self.id, code, text, data)
    }

    pub fn invalid(&self, text: &str) -> McpRefusal {
        self.refuse(INVALID_PARAMS, text, None)
    }

    pub fn unknown_method(&self) -> McpRefusal {
        // For an older client, 404 would mean that its session is gone.
        let status = if self.is_new { 404 } else { 200 };
        refusal(status, &self.id, UNKNOWN_METHOD, "Method not found", None)
    }

    /// `result` with what every answer has. One that says itself what it is keeps its `resultType`.
    pub fn answer(&self, mut result: Value) -> Value {
        if let Some(fields) = result.as_object_mut() {
            fields.entry("resultType").or_insert_with(|| json!("complete"));
            if let Some(meta) = fields.entry("_meta").or_insert_with(|| json!({})).as_object_mut() {
                meta.insert("io.modelcontextprotocol/serverInfo".into(), server());
            }
        }
        json!({ "jsonrpc": "2.0", "id": self.id, "result": result })
    }

    /// The answer to `server/discover`.
    pub fn discovered(capabilities: &Value) -> Value {
        json!({
            "supportedVersions": supported(), "capabilities": capabilities,
            "ttlMs": 0, "cacheScope": "private",
        })
    }

    /// The answer to `initialize`, with which clients of older versions begin.
    /// Has no `instructions`, because they would be added to every conversation.
    pub fn initialized(&self, capabilities: &Value) -> Value {
        let wanted = self.params.get("protocolVersion").and_then(Value::as_str);
        let known = OLD_VERSIONS.into_iter().find(|version| Some(*version) == wanted);
        let version = known.unwrap_or(OLD_VERSIONS[0]);
        json!({ "protocolVersion": version, "capabilities": capabilities, "serverInfo": server() })
    }
}

fn server() -> Value {
    json!({ "name": "huxflux", "version": env!("CARGO_PKG_VERSION") })
}

fn refusal(status: u16, id: &Value, code: i64, text: &str, data: Option<Value>) -> McpRefusal {
    let mut error = json!({ "code": code, "message": text });
    if let (Some(data), Some(error)) = (data, error.as_object_mut()) {
        error.insert("data".into(), data);
    }
    McpRefusal { status, body: json!({ "jsonrpc": "2.0", "id": id, "error": error }) }
}

fn supported() -> Vec<&'static str> {
    [VERSION].into_iter().chain(OLD_VERSIONS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(method: &str, params: &Value, headers: &[(&str, &str)]) -> Result<McpRequest, i64> {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
        let header = |name: &str| headers.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
        let read = McpRequest::read(body.as_bytes(), header, McpHeaders::Needed);
        read.map(Option::unwrap).map_err(|refusal| refusal.body["error"]["code"].as_i64().unwrap())
    }

    #[test]
    fn the_headers_repeat_what_the_message_says() {
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": VERSION });
        let same = [("mcp-protocol-version", VERSION), ("mcp-method", "tasks/get")];
        let params = json!({ "_meta": meta, "taskId": "ö" });
        assert_eq!(read("tasks/get", &params, &same), Err(HEADER_MISMATCH), "the name is missing");
        for (name, fits) in [("=?base64?w7Y=?=", true), ("=?base64?!?=", false), ("o", false)] {
            let headers = [same.as_slice(), &[("mcp-name", name)]].concat();
            assert_eq!(read("tasks/get", &params, &headers).is_ok(), fits, "{name}");
        }
        assert_eq!(read("ping", &json!({ "_meta": meta }), &same[..1]), Err(HEADER_MISMATCH));
        assert!(read("ping", &json!({}), &[]).is_ok(), "older clients don't send them");
        let read_it = json!({ "_meta": meta, "uri": "a", "name": "b" });
        let headers = [same[0], ("mcp-method", "resources/read"), ("mcp-name", "a")];
        assert!(read("resources/read", &read_it, &headers).is_ok());
    }

    #[test]
    fn an_answer_says_what_it_is() {
        let request = read("ping", &json!({}), &[]).unwrap();
        assert_eq!(request.answer(json!({}))["result"]["resultType"], "complete");
        assert_eq!(request.answer(json!({ "resultType": "task" }))["result"]["resultType"], "task");
        assert_eq!(request.unknown_method().status, 200);
        assert_eq!(request.invalid("x").body["error"]["code"], json!(INVALID_PARAMS));
    }
}
