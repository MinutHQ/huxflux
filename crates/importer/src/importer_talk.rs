//! Turns the messages of an earlier conversation into turns.

use huxflux_agents::{EarlierMessage, EarlierTurn, Happened};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde_json::Value;

/// In place of a message of the user.
pub(crate) const BEGINS: &str = "The conversation begins here.";
/// In bytes. An output that is longer is cut.
const LONGEST_OUTPUT: usize = 200_000;
const LONGEST_HINT: usize = 100;
/// What says most about a call, the best first.
const HINTS: &[&str] = &["command", "file_path", "path", "pattern", "query", "url", "description"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) by_user: bool,
    pub(crate) text: String,
    pub(crate) thinking: String,
    pub(crate) at_ms: Option<i64>,
    /// The name of the agent that sent it, or `system`.
    pub(crate) sender: Option<String>,
    /// Sent while the agent was working.
    pub(crate) in_turn: bool,
    /// Files that the agent showed, as JSON.
    pub(crate) files: String,
    pub(crate) calls: Vec<Call>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Call {
    pub(crate) tool: String,
    /// JSON.
    pub(crate) input: String,
    /// One line about how it went.
    pub(crate) result: Option<String>,
    pub(crate) output: Option<String>,
    /// What the agent said just before.
    pub(crate) before: String,
}

/// Earlier times are ISO texts, or what `SQLite` writes by itself. Both are UTC.
pub(crate) fn time(text: Option<&str>) -> Option<i64> {
    let text = text?.trim();
    let exact = text.parse::<Timestamp>().ok();
    let plain = || Some(text.parse::<DateTime>().ok()?.to_zoned(TimeZone::UTC).ok()?.timestamp());
    exact.or_else(plain).map(Timestamp::as_millisecond).filter(|at| *at > 0)
}

/// Sorted by time. A message without one belongs right after the one that was saved before it.
pub(crate) fn turns(messages: Vec<Message>, began_ms: i64) -> Vec<EarlierTurn> {
    let mut last = began_ms;
    let mut messages: Vec<(i64, Message)> = messages
        .into_iter()
        .map(|message| {
            last = message.at_ms.unwrap_or(last);
            (last, message)
        })
        .collect();
    messages.sort_by_key(|(at, _)| *at);
    let mut turns: Vec<EarlierTurn> = Vec::new();
    for (at, message) in messages {
        if message.by_user {
            if message.text.trim().is_empty() {
                continue;
            }
            let new = EarlierMessage { text: message.text, sender: message.sender, sent_at_ms: at };
            match turns.last_mut() {
                Some(turn) if message.in_turn => turn.happened.push(Happened::Message(new)),
                _ => turns.push(EarlierTurn { message: new, happened: Vec::new() }),
            }
            continue;
        }
        let happened = answer(message);
        if happened.is_empty() {
            continue;
        }
        if turns.is_empty() {
            let text = BEGINS.into();
            let message = EarlierMessage { text, sender: Some("system".into()), sent_at_ms: at };
            turns.push(EarlierTurn { message, happened: Vec::new() });
        }
        if let Some(turn) = turns.last_mut() {
            turn.happened.extend(happened);
        }
    }
    turns
}

fn answer(message: Message) -> Vec<Happened> {
    let mut happened = Vec::new();
    if !message.thinking.trim().is_empty() {
        happened.push(Happened::Thinking(message.thinking));
    }
    // Some harnesses saved what came before a call only with the call, and others also here.
    let mut rest = message.text.as_str();
    for call in message.calls {
        if !call.before.trim().is_empty() {
            rest = rest.trim_start().strip_prefix(call.before.trim()).unwrap_or(rest);
            happened.push(Happened::Text(call.before.clone()));
        }
        happened.push(called(call));
    }
    if !rest.trim().is_empty() {
        happened.push(Happened::Text(rest.trim_start().to_owned()));
    }
    let files = file_names(&message.files);
    if !files.is_empty() {
        happened.push(Happened::Text(format!("Showed these files: {}", files.join(", "))));
    }
    happened
}

fn called(call: Call) -> Happened {
    let input = match serde_json::from_str(&call.input) {
        Err(_) if call.input.trim().is_empty() => Value::Null,
        Err(_) => Value::String(call.input),
        Ok(input) => input,
    };
    let failed = call.result.as_deref().is_some_and(|result| result.to_lowercase().starts_with("error"));
    let tool = if call.tool.trim().is_empty() { "Tool" } else { call.tool.trim() };
    let hint = HINTS.iter().find_map(|name| input.get(name)?.as_str()?.lines().next());
    let title = match hint.filter(|hint| !hint.trim().is_empty()) {
        Some(hint) => format!("{tool}: {}", hint.trim().chars().take(LONGEST_HINT).collect::<String>()),
        None => tool.to_owned(),
    };
    Happened::ToolCall { title, input, output: call.output.or(call.result).map(cut), failed }
}

fn cut(mut text: String) -> String {
    if text.len() > LONGEST_OUTPUT {
        text.truncate(text.floor_char_boundary(LONGEST_OUTPUT));
        text.push_str("\n(The rest was left out.)");
    }
    text
}

fn file_names(files: &str) -> Vec<String> {
    let files: Value = serde_json::from_str(files).unwrap_or_default();
    let names = files.as_array().into_iter().flatten();
    names.filter_map(|file| Some(file.get("name")?.as_str()?.to_owned())).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user(text: &str, at_ms: i64) -> Message {
        Message { by_user: true, text: text.into(), at_ms: Some(at_ms), ..Message::default() }
    }

    fn agent(text: &str, at_ms: i64) -> Message {
        Message { by_user: false, ..user(text, at_ms) }
    }

    fn texts(turns: &[EarlierTurn]) -> Vec<Vec<String>> {
        let happened = |one: &Happened| match one {
            Happened::Thinking(text) => format!("thinking {text}"),
            Happened::Text(text) => text.clone(),
            Happened::ToolCall { title, .. } => format!("[{title}]"),
            Happened::Message(message) => format!("> {}", message.text),
            Happened::Entry { kind, .. } => kind.clone(),
        };
        let turn = |turn: &EarlierTurn| {
            let first = format!("> {}", turn.message.text);
            [first].into_iter().chain(turn.happened.iter().map(happened)).collect()
        };
        turns.iter().map(turn).collect()
    }

    #[test]
    fn each_message_of_the_user_starts_a_turn_unless_the_agent_was_working() {
        let during = Message { in_turn: true, ..user("faster", 3) };
        let messages = vec![user("a", 1), agent("one", 2), during, agent("two", 4), user("b", 5)];
        assert_eq!(texts(&turns(messages, 0)), [vec!["> a", "one", "> faster", "two"], vec!["> b"]]);
        let alone = Message { in_turn: true, ..user("first", 1) };
        assert_eq!(texts(&turns(vec![alone], 0)), [vec!["> first"]]);
    }

    #[test]
    fn it_can_begin_with_the_agent_and_empty_messages_are_skipped() {
        let messages = vec![agent(" ", 1), agent("hello", 2), user(" ", 3), agent("more", 4)];
        assert_eq!(texts(&turns(messages, 0)), [vec!["> The conversation begins here.", "hello", "more"]]);
    }

    #[test]
    fn messages_without_a_time_stay_where_they_were_saved() {
        let lost = Message { at_ms: None, ..agent("answer", 0) };
        let turns = turns(vec![user("late", 9), user("early", 1), lost], 0);
        assert_eq!(texts(&turns), [vec!["> early", "answer"], vec!["> late"]]);
        let first = Message { at_ms: None, ..user("x", 0) };
        assert_eq!(super::turns(vec![first], 7)[0].message.sent_at_ms, 7);
    }

    #[test]
    fn what_was_said_before_a_call_is_there_once_and_in_its_place() {
        let call = |before: &str| Call { tool: "Read".into(), before: before.into(), ..Call::default() };
        let calls = vec![call("First I look."), call("Now again.")];
        for text in ["Done.", "First I look.\n\nNow again.\n\nDone."] {
            let message = Message { calls: calls.clone(), ..agent(text, 2) };
            let turns = turns(vec![user("go", 1), message], 0);
            let expected = ["> go", "First I look.", "[Read]", "Now again.", "[Read]", "Done."];
            assert_eq!(texts(&turns), [expected], "{text}");
        }
    }

    #[test]
    fn calls_keep_what_went_in_and_out() {
        let call = |input: &str, result: &str, output: Option<&str>| {
            let (result, output) = (Some(result.to_owned()), output.map(Into::into));
            called(Call { tool: "Bash".into(), input: input.into(), result, output, before: String::new() })
        };
        let expected = |title: &str, input, output: &str, failed| Happened::ToolCall {
            title: title.into(),
            input,
            output: Some(output.into()),
            failed,
        };
        let input = json!({ "command": "ls\npwd" });
        assert_eq!(call(&input.to_string(), "ok", Some("a")), expected("Bash: ls", input, "a", false));
        assert_eq!(call("{oops", "Error: no", None), expected("Bash", json!("{oops"), "Error: no", true));
        let long = "å".repeat(LONGEST_OUTPUT);
        let Happened::ToolCall { output, .. } = call("{}", "", Some(&long)) else { panic!() };
        assert!(output.unwrap().len() < LONGEST_OUTPUT + 100);
    }

    #[test]
    fn files_that_were_shown_are_named() {
        let files = r#"[{"name":"a.png","file":"1","size":3},{"size":1},7]"#.into();
        let message = Message { files, ..agent("", 1) };
        assert_eq!(texts(&turns(vec![user("x", 0), message], 0)), [["> x", "Showed these files: a.png"]]);
        assert_eq!(file_names("nonsense"), Vec::<String>::new());
    }

    #[test]
    fn both_kinds_of_times_are_read_and_nonsense_is_not() {
        let at = time(Some("2025-03-01T10:00:00.000Z"));
        assert_eq!(at, Some(1_740_823_200_000));
        assert_eq!(time(Some("2025-03-01 10:00:00")), at);
        for wrong in ["", "yesterday", "0001-01-01T00:00:00Z", "2025-13-01T10:00:00Z"] {
            assert_eq!(time(Some(wrong)), None, "{wrong}");
        }
        assert_eq!(time(None), None);
    }
}
