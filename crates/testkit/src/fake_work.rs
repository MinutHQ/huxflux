//! Steps in which the fake agent does real work, and shows it as real agents do.

#![expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{fake_agent::Agent, fake_tools};

/// Names a folder in which the agent leaves a file and waits until someone takes it, such as around each use of a tool.
/// So several agents do things in the same order each time. Without the folder, nothing waits.
pub const PACE: &str = "HUXFLUX_FAKE_PACE";

/// Returns false for a step that isn't one of these. `number` tells uses of tools apart.
pub(crate) fn work(step: &str, rest: &str, number: u32) -> bool {
    match step {
        // `\n` starts a line in it.
        "tell" => Agent::say(&rest.replace("\\n", "\n")),
        "think" => send(&json!({ "sessionUpdate": "agent_thought_chunk", "content": text(rest) })),
        "plan" => plan(rest),
        "run" => run(rest, number),
        "open" => open(rest, number),
        "picture" => picture(rest),
        "write" => write(rest, number),
        "until" => until(rest),
        _ => return false,
    }
    true
}

fn send(update: &Value) {
    Agent::update("ses-1", update);
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// Steps with `; ` between them. One that is done starts with `x `, and the one it works on with `> `.
fn plan(steps: &str) {
    let entries = steps.split("; ").map(|step| {
        let (status, content) = match (step.strip_prefix("x "), step.strip_prefix("> ")) {
            (Some(done), _) => ("completed", done),
            (_, Some(now)) => ("in_progress", now),
            _ => ("pending", step),
        };
        json!({ "content": content, "status": status, "priority": "medium" })
    });
    send(&json!({ "sessionUpdate": "plan", "entries": entries.collect::<Vec<_>>() }));
}

/// What came out of using a tool.
struct Done {
    worked: bool,
    content: Value,
    output: Value,
}

impl Done {
    fn new(worked: bool, content: Value) -> Self {
        Self { worked, content, output: Value::Null }
    }
}

fn call(number: u32, kind: &str, title: &str, input: &Value, work: impl FnOnce() -> Done) {
    let id = format!("call-{number}");
    send(&json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": title, "kind": kind,
        "status": "in_progress", "rawInput": input }));
    let Done { worked, content, output } = work();
    let status = if worked { "completed" } else { "failed" };
    send(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status,
        "content": [content], "rawOutput": output }));
}

fn shown(output: &str) -> Value {
    json!({ "type": "content", "content": text(output) })
}

fn run(command: &str, number: u32) {
    call(number, "execute", command, &json!({ "command": command }), || {
        let done = Command::new("/bin/sh").args(["-c", command]).output().unwrap();
        let printed = [done.stdout, done.stderr].concat();
        let output = json!({ "exit_code": done.status.code() });
        Done { output, ..Done::new(done.status.success(), shown(&String::from_utf8_lossy(&printed))) }
    });
}

fn open(path: &str, number: u32) {
    call(number, "read", &format!("Read {path}"), &json!({ "path": path }), || {
        match fs::read_to_string(path) {
            Ok(content) => Done::new(true, shown(&content)),
            Err(error) => Done::new(false, shown(&error.to_string())),
        }
    });
}

/// Shows a PNG file.
fn picture(path: &str) {
    let data = STANDARD.encode(fs::read(path).unwrap());
    let content = json!({ "type": "image", "mimeType": "image/png", "data": data });
    send(&json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
}

/// The path and the new content, in which `\n` starts a line.
fn write(rest: &str, number: u32) {
    let (path, content) = rest.split_once(' ').unwrap();
    let content = content.replace("\\n", "\n");
    call(number, "edit", &format!("Edit {path}"), &json!({ "path": path }), || {
        let before = fs::read_to_string(path).ok();
        fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
        fs::write(path, &content).unwrap();
        Done::new(true, json!({ "type": "diff", "path": path, "oldText": before, "newText": content }))
    });
}

/// Goes on once someone has made this file.
fn until(path: &str) {
    while !Path::new(path).exists() {
        sleep(Duration::from_millis(2));
    }
}

/// A tool of the hub, with its arguments.
pub(crate) fn use_tool(server: &Value, rest: &str, number: u32) {
    let (name, arguments) = rest.split_once(' ').unwrap();
    let input = serde_json::from_str(arguments).unwrap();
    call(number, "other", name, &input, || {
        keep_pace();
        let answer = fake_tools::call(server, name, arguments);
        keep_pace();
        Done::new(true, shown(&answer))
    });
}

/// The file is named after where the agent works, so that the order doesn't depend on which one was faster.
pub(crate) fn keep_pace() {
    let Some(folder) = std::env::var_os(PACE).map(PathBuf::from) else { return };
    let place = std::env::current_dir().unwrap().to_str().unwrap().replace('/', "-");
    let file = folder.join(format!("{place}-{}", std::process::id()));
    if fs::write(&file, "").is_ok() {
        while file.exists() {
            sleep(Duration::from_millis(1));
        }
    }
}
