//! Checks messages against the official schemas. Where these are from is in `tests/schemas`.

use boon::{Compiler, Schemas};
use serde_json::Value;

const EVENTS: &str = include_str!("../schemas/mcp-events.json");
const TASKS: &str = include_str!("../schemas/mcp-tasks.json");

/// `name` is the one in the schema.
pub(crate) fn event_message(name: &str, message: &Value) {
    check(EVENTS, name, message);
}

pub(crate) fn task_message(name: &str, message: &Value) {
    check(TASKS, name, message);
}

fn check(official: &str, name: &str, message: &Value) {
    let (mut compiler, mut schemas) = (Compiler::new(), Schemas::new());
    compiler.enable_format_assertions();
    compiler.add_resource("official.json", serde_json::from_str(official).unwrap()).unwrap();
    let schema = compiler.compile(&format!("official.json#/$defs/{name}"), &mut schemas).unwrap();
    let wrong = schemas.validate(message, schema).err().map(|error| format!("{error:#}"));
    assert!(wrong.is_none(), "{name}: {} in {message}", wrong.unwrap_or_default());
}
