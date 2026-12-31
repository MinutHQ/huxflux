//! What our own agents ask over MCP. A server with only tools needs few methods. Pure.

use serde_json::{Value, json};

use crate::{
    tools_envelope::{McpRefusal, McpRequest},
    tools_model::Told,
};

#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    Discover,
    Initialize,
    Ping,
    List,
    Call { name: String, arguments: Value },
}

pub(crate) fn asked(request: &McpRequest) -> Result<Asked, McpRefusal> {
    Ok(match request.method.as_str() {
        "server/discover" => Asked::Discover,
        "initialize" => Asked::Initialize,
        "ping" => Asked::Ping,
        "tools/list" => Asked::List,
        "tools/call" => {
            let Some(name) = request.params.get("name").and_then(Value::as_str) else {
                return Err(request.invalid("Say which tool to call."));
            };
            let arguments = request.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Asked::Call { name: name.into(), arguments }
        }
        _ => return Err(request.unknown_method()),
    })
}

pub(crate) fn capabilities() -> Value {
    json!({ "tools": {} })
}

pub(crate) fn listed(tools: &[Value]) -> Value {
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
    use crate::tools_envelope::McpHeaders;

    const VERSION: &str = "2026-07-28";
    const INVALID_JSON: i64 = -32700;
    const INVALID_REQUEST: i64 = -32600;
    const UNKNOWN_METHOD: i64 = -32601;
    const INVALID_PARAMS: i64 = -32602;
    const HEADER_MISMATCH: i64 = -32020;
    const UNSUPPORTED_VERSION: i64 = -32022;

    fn code(refusal: &McpRefusal) -> (u16, i64) {
        (refusal.status, refusal.body["error"]["code"].as_i64().unwrap())
    }

    fn read(
        method: &str,
        version: Option<&str>,
        mut params: Value,
        headers: &[(&str, &str)],
    ) -> Result<McpRequest, McpRefusal> {
        if let Some(version) = version {
            params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": version });
        }
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
        let header = |name: &str| headers.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
        Ok(McpRequest::read(body.as_bytes(), header, McpHeaders::Checked)?.unwrap())
    }

    fn ask(
        method: &str,
        version: Option<&str>,
        params: Value,
        headers: &[(&str, &str)],
    ) -> Result<Asked, (u16, i64)> {
        read(method, version, params, headers).and_then(|request| asked(&request)).map_err(|refusal| {
            assert_eq!(refusal.body["id"], json!(7));
            code(&refusal)
        })
    }

    #[test]
    fn old_clients_open_a_session_and_get_a_version_they_know() {
        for (wanted, given) in
            [("2025-06-18", "2025-06-18"), ("2025-11-25", "2025-11-25"), ("1999", "2025-11-25")]
        {
            let request = read("initialize", None, json!({ "protocolVersion": wanted }), &[]).unwrap();
            assert_eq!(asked(&request), Ok(Asked::Initialize));
            assert_eq!(request.initialized(&capabilities())["protocolVersion"], given);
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
        let open = |body: &[u8]| McpRequest::read(body, |_| None, McpHeaders::Checked);
        assert_eq!(open(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), Ok(None));
        for (body, code) in [("{", INVALID_JSON), ("[]", INVALID_REQUEST), ("7", INVALID_REQUEST)] {
            assert_eq!(open(body.as_bytes()).unwrap_err().body["error"]["code"], json!(code), "{body}");
        }
    }
}
