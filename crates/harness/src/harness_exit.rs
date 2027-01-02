//! How a command of an agent ended.

use serde_json::{Map, Value};

/// Claude's harness begins what a failed command printed with this.
const IN_WORDS: &str = "Exit code ";

/// `None` if the harness doesn't say it. Never a guess from whether the tool worked.
pub(crate) fn exit_code(call: &Map<String, Value>, meta: Option<&Value>) -> Option<i64> {
    let code = |of: &Value| of.get("exit_code").or_else(|| of.get("exitCode"))?.as_i64();
    let said = meta.and_then(|meta| code(meta.get("terminal_exit")?));
    let output = call.get("rawOutput");
    said.or_else(|| code(output?)).or_else(|| {
        let is = |field: &str, value: &str| call.get(field).is_some_and(|is| is == value);
        if !is("kind", "execute") || !is("status", "failed") {
            return None;
        }
        let output = output?;
        let text = output.as_str().or_else(|| output.get(0)?.get("text")?.as_str())?;
        text.strip_prefix(IN_WORDS)?.lines().next()?.trim().parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn code(call: &Value, meta: Option<&Value>) -> Option<i64> {
        exit_code(call.as_object().unwrap(), meta)
    }

    #[test]
    fn it_is_read_from_every_form_that_harnesses_use() {
        let failed = |output: Value| json!({ "kind": "execute", "status": "failed", "rawOutput": output });
        for (call, expected) in [
            (json!({ "rawOutput": { "exit_code": 0 } }), Some(0)),
            (json!({ "rawOutput": { "exitCode": 2 } }), Some(2)),
            (failed(json!("Exit code 127\nsh: nope: not found")), Some(127)),
            (failed(json!([{ "type": "text", "text": "Exit code 1" }])), Some(1)),
        ] {
            assert_eq!(code(&call, None), expected, "{call}");
        }
        let meta = json!({ "terminal_exit": { "exit_code": 3, "signal": null } });
        assert_eq!(code(&json!({}), Some(&meta)), Some(3));
    }

    #[test]
    fn it_is_never_a_guess() {
        let call = |kind: &str, status: &str, output: Value| json!({ "kind": kind, "status": status, "rawOutput": output });
        for call in [
            json!({}),
            call("execute", "completed", json!("fine")),
            call("execute", "completed", json!("Exit code 4 is what the manual says")),
            call("read", "failed", json!("Exit code 4")),
            call("execute", "failed", json!("Exit code unknown")),
            call("execute", "failed", json!("It was aborted.")),
            call("execute", "failed", json!({ "exit_code": null })),
            call("execute", "failed", json!([])),
        ] {
            assert_eq!(code(&call, None), None, "{call}");
        }
        let meta = json!({ "terminal_exit": { "exit_code": null } });
        assert_eq!(code(&json!({}), Some(&meta)), None);
    }
}
