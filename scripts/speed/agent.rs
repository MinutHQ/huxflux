//! A simulated coding agent for both servers. It speaks ACP for the new one and Claude's
//! `stream-json` for the earlier one, and writes the same pieces at the same pace in both.
//!
//! The message says what to do: `speed=<stream|burst>,<number>,<pieces per second or tool calls>,<seconds>,<file>`.
//! It starts once that file exists, so that all agents start together. Every piece holds a
//! mark, `[p<number>:<count>:<microseconds>]`, with the moment just before it was written.

use std::{
    env,
    fs::File,
    io::{BufRead, Write, stdin, stdout},
    os::fd::FromRawFd,
    path::Path,
    process::exit,
    thread::sleep,
    time::Duration,
};

#[repr(C)]
struct Moment {
    seconds: i64,
    nanoseconds: i64,
}

unsafe extern "C" {
    fn clock_gettime(clock: i32, at: *mut Moment) -> i32;
}

/// Since the computer started: the same clock in every process, also in Node's `process.hrtime`.
fn now() -> i64 {
    const MONOTONIC: i32 = 1;
    let mut at = Moment { seconds: 0, nanoseconds: 0 };
    unsafe { clock_gettime(MONOTONIC, &mut at) };
    at.seconds * 1_000_000 + at.nanoseconds / 1000
}

/// The text of a field at the top of a JSON object, as it is written there.
fn field<'a>(object: &'a str, name: &str) -> Option<&'a str> {
    let (mut depth, mut is_text, mut is_escaped) = (0, false, false);
    let mut start = 0;
    let mut found = false;
    for (at, byte) in object.bytes().enumerate() {
        if is_text {
            match byte {
                _ if is_escaped => is_escaped = false,
                b'\\' => is_escaped = true,
                b'"' => is_text = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => is_text = true,
            b'{' | b'[' => {
                depth += 1;
                if depth == 1 {
                    start = at + 1;
                }
            }
            b':' if depth == 1 => {
                found = object[start..at].trim().trim_matches('"') == name;
                start = at + 1;
            }
            b',' | b'}' if depth == 1 => {
                if found {
                    return Some(object[start..at].trim());
                }
                start = at + 1;
            }
            b'}' | b']' => depth -= 1,
            _ => {}
        }
    }
    None
}

struct Task {
    is_burst: bool,
    agent: u32,
    rate: u64,
    seconds: u64,
    go: String,
}

fn task(message: &str) -> Option<Task> {
    let (_, rest) = message.split_once("speed=")?;
    let end = rest.find(|c: char| c == '"' || c == '\\' || c.is_whitespace()).unwrap_or(rest.len());
    let mut parts = rest[..end].splitn(5, ',');
    Some(Task {
        is_burst: parts.next()? == "burst",
        agent: parts.next()?.parse().ok()?,
        rate: parts.next()?.parse().ok()?,
        seconds: parts.next()?.parse().ok()?,
        go: parts.next()?.to_owned(),
    })
}

#[derive(Clone, Copy)]
enum Speaks {
    Acp,
    Claude,
}

struct Agent {
    speaks: Speaks,
    /// Without a buffer, so that every piece leaves at once.
    output: File,
}

impl Agent {
    fn line(&mut self, text: &str) {
        if self.output.write_all(format!("{text}\n").as_bytes()).is_err() {
            exit(0);
        }
    }

    fn update(&mut self, update: &str) {
        self.line(&format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"ses-1","update":{update}}}}}"#
        ));
    }

    fn say(&mut self, text: &str) {
        match self.speaks {
            Speaks::Acp => self.update(&format!(
                r#"{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"{text}"}}}}"#
            )),
            Speaks::Claude => self.line(&format!(
                r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"{text}"}}]}}}}"#
            )),
        }
    }

    fn call(&mut self, id: &str, text: &str) {
        match self.speaks {
            Speaks::Acp => self.update(&format!(
                r#"{{"sessionUpdate":"tool_call","toolCallId":"{id}","title":"Bash","kind":"execute","status":"pending","rawInput":{{"command":"{text}"}}}}"#
            )),
            Speaks::Claude => self.line(&format!(
                r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"{id}","name":"Bash","input":{{"command":"{text}"}}}}]}}}}"#
            )),
        }
    }

    fn called(&mut self, id: &str, text: &str) {
        match self.speaks {
            Speaks::Acp => self.update(&format!(
                r#"{{"sessionUpdate":"tool_call_update","toolCallId":"{id}","status":"completed","content":[{{"type":"content","content":{{"type":"text","text":"{text}"}}}}]}}"#
            )),
            Speaks::Claude => self.line(&format!(
                r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"{text}"}}]}}}}"#
            )),
        }
    }

    fn work(&mut self, message: &str) {
        let Some(task) = task(message) else { return self.say("Done.") };
        let agent = task.agent;
        self.say(&format!("[r{agent}:0:{}] ", now()));
        while !Path::new(&task.go).exists() {
            sleep(Duration::from_millis(5));
        }
        let count = if task.is_burst { self.burst(&task) } else { self.stream(&task) };
        self.say(&format!("[e{agent}:{count}:{}]", now()));
    }

    /// At an even pace, each agent at its own moment. What is late is caught up.
    fn stream(&mut self, task: &Task) -> u64 {
        let pause = 1_000_000 / task.rate as i64;
        let started = now() + i64::from(task.agent) * 7919 % pause;
        let count = task.rate * task.seconds;
        for number in 0..count {
            let due = started + number as i64 * pause;
            if let Ok(wait) = u64::try_from(due - now()) {
                sleep(Duration::from_micros(wait));
            }
            self.say(&format!("[p{}:{number}:{}] and a few more words. ", task.agent, now()));
        }
        count
    }

    /// Tool calls as fast as they are read. Each is two pieces: the call and its result.
    fn burst(&mut self, task: &Task) -> u64 {
        let id = std::process::id();
        for number in 0..task.rate {
            let call = format!("call-{id}-{}-{number}", task.agent);
            let mark = |piece| format!("[p{}:{piece}:{}] ls -la src", task.agent, now());
            self.call(&call, &mark(number * 2));
            self.called(&call, &mark(number * 2 + 1));
        }
        task.rate * 2
    }

    fn acp(&mut self, line: &str) {
        let id = field(line, "id").unwrap_or("null").to_owned();
        let result = match field(line, "method").unwrap_or_default().trim_matches('"') {
            "initialize" => {
                r#"{"protocolVersion":1,"agentCapabilities":{"loadSession":false,"sessionCapabilities":{"resume":{}},"promptCapabilities":{"image":true},"mcpCapabilities":{"http":true}}}"#
            }
            "session/new" => r#"{"sessionId":"ses-1","configOptions":[]}"#,
            "session/resume" | "session/set_config_option" => r#"{"configOptions":[]}"#,
            "session/prompt" => {
                self.work(line);
                r#"{"stopReason":"end_turn"}"#
            }
            _ => return,
        };
        self.line(&format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#));
    }

    fn claude(&mut self, line: &str) {
        if field(line, "type") != Some("\"user\"") {
            return;
        }
        self.line(&format!(
            r#"{{"type":"system","subtype":"init","session_id":"ses-{}"}}"#,
            std::process::id()
        ));
        self.work(line);
        self.line(r#"{"type":"result","subtype":"success","is_error":false,"usage":{"input_tokens":10,"output_tokens":10}}"#);
    }
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let has = |wanted: &str| arguments.iter().any(|argument| argument == wanted);
    let speaks = match () {
        () if has("acp") => Speaks::Acp,
        () if has("stream-json") => Speaks::Claude,
        // The earlier server asks for a title this way, and for the version.
        () => return println!("Speed test"),
    };
    stdout().flush().ok();
    let mut agent = Agent { speaks, output: unsafe { File::from_raw_fd(1) } };
    for line in stdin().lock().lines() {
        let Ok(line) = line else { return };
        match speaks {
            Speaks::Acp => agent.acp(&line),
            Speaks::Claude => agent.claude(&line),
        }
    }
}
