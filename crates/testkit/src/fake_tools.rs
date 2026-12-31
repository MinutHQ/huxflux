//! The fake agent's side of the Model Context Protocol, for one server that the test program was given.

#![expect(clippy::indexing_slicing, reason = "a missing field gives null, and the test then fails")]

use std::{
    io::{Read, Write},
    net::TcpStream,
    process::{Command, Stdio, exit},
};

use serde_json::{Value, json};

const VERSION: &str = "2026-07-28";

/// The names of the server's tools, or "none" without a server.
pub(crate) fn list(server: &Value) -> String {
    if server.is_null() {
        return "none".into();
    }
    match ask(server, "tools/list", json!({})) {
        Ok(result) => {
            let tools = result["tools"].as_array().unwrap();
            tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>().join(",")
        }
        Err(problem) => problem,
    }
}

pub(crate) fn call(server: &Value, name: &str, arguments: &str) -> String {
    let arguments: Value = serde_json::from_str(arguments).unwrap();
    match ask(server, "tools/call", json!({ "name": name, "arguments": arguments })) {
        Ok(result) => result["content"][0]["text"].as_str().unwrap().to_owned(),
        Err(problem) => problem,
    }
}

pub(crate) fn token(server: &Value) -> &str {
    server["headers"][0]["value"].as_str().unwrap().strip_prefix("Bearer ").unwrap()
}

/// What the command printed, and its exit code. As in an agent's own shell, it inherits the environment.
#[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
pub(crate) fn shell(command: &str) -> String {
    let done = Command::new("/bin/sh").args(["-c", command]).output().unwrap();
    let printed = [done.stdout, done.stderr].concat();
    format!("{}[{}]", String::from_utf8(printed).unwrap(), done.status.code().unwrap())
}

/// Like a server for tools or for a language: it runs as long as the agent keeps its input and output open.
#[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
pub(crate) fn talk_to(command: &str) {
    let shell =
        Command::new("/bin/sh").args(["-c", command]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
    std::mem::forget(shell.unwrap());
}

/// A command in the background that nobody waits for, so it stays a zombie after its end.
#[expect(
    clippy::disallowed_methods,
    clippy::zombie_processes,
    reason = "a small program of its own, not part of a server"
)]
pub(crate) fn leave(command: &str) {
    let quiet = || Stdio::null();
    Command::new("/bin/sh")
        .args(["-c", command])
        .stdin(quiet())
        .stdout(quiet())
        .stderr(quiet())
        .spawn()
        .unwrap();
}

/// The explanation comes a moment after the end, as it can with real programs.
#[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
pub(crate) fn crash(explanation: &str) -> ! {
    let script = "sleep 0.2; echo \"$1\" >&2";
    // The full path, because tests can run without a `PATH`.
    Command::new("/bin/sh").args(["-c", script, "sh", explanation]).stdout(Stdio::null()).spawn().unwrap();
    exit(3);
}

fn ask(server: &Value, method: &str, mut params: Value) -> Result<Value, String> {
    let meta = json!({ "io.modelcontextprotocol/protocolVersion": VERSION, "io.modelcontextprotocol/clientCapabilities": {} });
    params["_meta"] = meta;
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let address = server["url"].as_str().unwrap().strip_prefix("http://").unwrap();
    let (host, path) = address.split_once('/').unwrap();
    let mut connection = TcpStream::connect(host).unwrap();
    write!(
        connection,
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\n\
         MCP-Protocol-Version: {VERSION}\r\nMcp-Method: {method}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        token(server),
        body.len(),
    )
    .unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap();
    let mut answer: Value = serde_json::from_str(body).unwrap();
    if answer["result"].is_object() { Ok(answer["result"].take()) } else { Err(format!("refused {status}")) }
}
