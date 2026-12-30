//! The `hux` command. It knows no tools itself: it asks the runner on this machine, which knows who is asking.

mod hux_inside;
mod hux_runner;
mod hux_tool;

use std::{
    io::{self, Read, Write},
    path::Path,
};

use serde_json::{Value, json};

pub use crate::hux_inside::{INSIDE, inside, run_inside};
use crate::{hux_runner::Runner, hux_tool::Tool};

/// Set by the runner. Holds the path of the socket that belongs to this agent.
pub const SOCKET: &str = "HUXFLUX_SOCKET";

pub const DONE: u8 = 0;
pub const FAILED: u8 = 1;
pub const WRONG_USE: u8 = 2;
/// Not done yet. An error for the shell, so that `hux … && next` doesn't continue as if it were.
pub const WAITING: u8 = 3;

/// What the process has: its input and its two outputs.
pub struct Terminal<'a> {
    pub input: &'a mut dyn Read,
    pub output: &'a mut dyn Write,
    pub problems: &'a mut dyn Write,
}

/// Returns the exit code.
pub fn run(arguments: Vec<String>, socket: Option<&Path>, terminal: &mut Terminal<'_>) -> io::Result<u8> {
    let (to, code, text) = match answer(arguments, socket, terminal.input) {
        Ok((code, text)) => (&mut terminal.output, code, text),
        Err(Problem::Use(text)) => (&mut terminal.problems, WRONG_USE, text),
        Err(Problem::Failed(text)) => (&mut terminal.problems, FAILED, text),
    };
    writeln!(to, "{}", text.trim_end())?;
    Ok(code)
}

enum Problem {
    Use(String),
    Failed(String),
}

fn answer(
    mut arguments: Vec<String>,
    socket: Option<&Path>,
    input: &mut dyn Read,
) -> Result<(u8, String), Problem> {
    let runner = Runner::at(socket).map_err(Problem::Failed)?;
    let tools = tools(&runner)?;
    let is_json = arguments.first().is_some_and(|first| first == "--json");
    if is_json {
        arguments.remove(0);
    }
    if arguments.first().is_none_or(|first| matches!(first.as_str(), "help" | "--help" | "-h")) {
        return Ok((DONE, hux_tool::list(&tools)));
    }
    let name = arguments.remove(0);
    let tool = tools.iter().find(|tool| tool.is_called(&name)).ok_or_else(|| {
        Problem::Use(format!("There is no tool called {name}. Run `hux` to see what there is."))
    })?;
    if arguments.iter().any(|argument| matches!(argument.as_str(), "--help" | "-h")) {
        return Ok((DONE, tool.help()));
    }
    // Also after the tool's name, unless the tool itself has an option called that.
    let after = arguments.iter().position(|argument| argument == "--json" && !tool.takes("json"));
    if let Some(at) = after {
        arguments.remove(at);
    }
    let content = tool.read(arguments, input).map_err(|problem| {
        Problem::Use(format!("{problem} Run `hux {} --help` to see how to use it.", tool.name))
    })?;
    let result = runner
        .ask("tools/call", &json!({ "name": tool.name, "arguments": content }))
        .map_err(Problem::Failed)?;
    told(&result, is_json || after.is_some())
}

fn tools(runner: &Runner<'_>) -> Result<Vec<Tool>, Problem> {
    let mut listed = runner.ask("tools/list", &json!({})).map_err(Problem::Failed)?;
    match listed.get_mut("tools").map(Value::take) {
        Some(Value::Array(tools)) => Ok(tools.into_iter().filter_map(Tool::from_listed).collect()),
        _ => Err(Problem::Failed("The answer has no tools in it. Update Huxflux on this machine.".into())),
    }
}

/// What a call gave: its exit code and what to print.
fn told(result: &Value, is_json: bool) -> Result<(u8, String), Problem> {
    let parts = result.get("content").and_then(Value::as_array).into_iter().flatten();
    let texts: Vec<_> = parts.filter_map(|part| part.get("text")?.as_str()).collect();
    let text = texts.join("\n");
    let waiting_for = result.pointer("/_meta/huxflux~1waiting_for");
    let code = match (result.get("isError"), waiting_for) {
        (Some(Value::Bool(true)), _) => FAILED,
        (_, Some(_)) => WAITING,
        _ => DONE,
    };
    if is_json {
        let answer = json!({ "done": code == DONE, "text": text, "waiting_for": waiting_for });
        return Ok((code, answer.to_string()));
    }
    if code == FAILED { Err(Problem::Failed(text)) } else { Ok((code, text)) }
}
