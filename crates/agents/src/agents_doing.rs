//! What an agent does now, in a few words. From what its harness says about the tool that it uses.

use std::collections::BTreeSet;

use huxflux_protocol::ToolCall;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// In characters. A row of a list has no room for more.
const LONGEST: usize = 80;

/// What an agent does now, or did last in this turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Doing {
    /// The `kind` of the tool call, such as `read`, `edit`, `execute` or `search`. For an icon. There can be new ones.
    pub kind: Option<String>,
    /// One short line, such as `Editing tour.ts`. Show it as it is.
    pub text: String,
}

/// `None` if the harness says too little.
pub(crate) fn doing(content: &Value) -> Option<Doing> {
    let call: ToolCall = serde_json::from_value(content.clone()).ok()?;
    let title =
        call.title.as_deref().map(|title| title.trim().trim_matches('`')).filter(|one| !one.is_empty());
    let text = match call.kind.as_deref() {
        Some("edit") => about_files("Editing", &call),
        Some("read") => about_files("Reading", &call),
        Some("delete") => about_files("Deleting", &call),
        Some("move") => about_files("Moving", &call),
        Some("execute") => command(&call),
        Some("search") => {
            input(&call, &["pattern", "query"]).map(|what| format!("Searching for {}", what.trim()))
        }
        _ => None,
    };
    let text = text.or_else(|| title.map(named))?;
    Some(Doing { kind: call.kind, text: short(&text) })
}

/// The name of a tool alone says little.
fn named(title: &str) -> String {
    if title.contains(char::is_whitespace) { title.to_owned() } else { format!("Using {title}") }
}

fn input<'a>(call: &'a ToolCall, names: &[&str]) -> Option<&'a str> {
    let input = call.raw_input.as_ref()?;
    names.iter().find_map(|name| input.get(name)?.as_str()).filter(|text| !text.trim().is_empty())
}

fn about_files(verb: &str, call: &ToolCall) -> Option<String> {
    let places = call.locations.iter().flatten().map(|place| place.path.as_str());
    let mut files: BTreeSet<&str> = places.collect();
    if files.is_empty() {
        files.extend(input(call, &["path", "file_path", "filePath"]));
    }
    match files.len() {
        0 => None,
        1 => files
            .first()?
            .rsplit(['/', '\\'])
            .find(|name| !name.is_empty())
            .map(|name| format!("{verb} {name}")),
        many => Some(format!("{verb} {many} files")),
    }
}

/// In the words of the agent, if it has any for it.
fn command(call: &ToolCall) -> Option<String> {
    if let Some(description) = input(call, &["description"]) {
        return Some(description.to_owned());
    }
    // Some harnesses list the parts, with the shell first.
    let parts = call.raw_input.as_ref().and_then(|input| input.get("command")?.as_array()?.last()?.as_str());
    let command = input(call, &["command", "cmd"]).or(parts)?.trim();
    // Where it does that is never the interesting part.
    let moved = command.starts_with("cd ").then(|| command.split_once("&& ")).flatten();
    Some(format!("Running {}", moved.map_or(command, |(_, rest)| rest)))
}

/// Its first line, and not too long.
fn short(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim_end();
    if line.chars().count() <= LONGEST {
        return line.to_owned();
    }
    let start: String = line.chars().take(LONGEST - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn text(content: &Value) -> Option<String> {
        doing(content).map(|doing| doing.text)
    }

    #[test]
    fn it_says_what_a_tool_does_in_a_few_words() {
        let places = |paths: &[&str]| -> Value { paths.iter().map(|path| json!({ "path": path })).collect() };
        for (call, expected) in [
            (
                json!({ "kind": "edit", "title": "Edit", "locations": places(&["/a/tour.ts"]) }),
                "Editing tour.ts",
            ),
            (json!({ "kind": "edit", "locations": places(&["/a/b.ts", "/a/b.ts"]) }), "Editing b.ts"),
            (json!({ "kind": "edit", "locations": places(&["/a/b.ts", "/c/b.ts"]) }), "Editing 2 files"),
            (json!({ "kind": "read", "rawInput": { "file_path": "src/a.rs" } }), "Reading a.rs"),
            (json!({ "kind": "read", "locations": places(&["C:\\work\\src\\"]) }), "Reading src"),
            (json!({ "kind": "read", "title": "Read the log" }), "Read the log"),
            (json!({ "kind": "execute", "rawInput": { "command": "npm test" } }), "Running npm test"),
            (
                json!({ "kind": "execute", "rawInput": { "command": "npm test", "description": "Run the tests" } }),
                "Run the tests",
            ),
            (json!({ "kind": "execute", "rawInput": { "command": "cd /a/b && make" } }), "Running make"),
            (json!({ "kind": "execute", "rawInput": { "command": ["sh", "-c", "ls\nls"] } }), "Running ls"),
            (json!({ "kind": "execute", "title": "`git status`" }), "git status"),
            (json!({ "kind": "search", "rawInput": { "pattern": "night" } }), "Searching for night"),
            (json!({ "kind": "other", "title": "ask_for_secret" }), "Using ask_for_secret"),
            (json!({ "title": "Compare the colors" }), "Compare the colors"),
        ] {
            assert_eq!(text(&call).as_deref(), Some(expected), "{call}");
        }
        for nothing in [json!({}), json!({ "kind": "edit", "title": " " }), json!([])] {
            assert_eq!(text(&nothing), None, "{nothing}");
        }
    }

    #[test]
    fn it_is_never_longer_than_a_row() {
        let call = json!({ "kind": "execute", "rawInput": { "command": "å".repeat(200) } });
        let text = text(&call).unwrap();
        assert_eq!(text.chars().count(), LONGEST);
        assert!(text.ends_with('…'));
    }
}
