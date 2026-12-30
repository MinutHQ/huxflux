//! A coding agent that speaks ACP and does what its message says, one step per line.
//!
//! It runs as a real program: the test's own binary, started again. Call `fake_agent!()` in the crate's `tests/main.rs`.

#![expect(
    clippy::disallowed_methods,
    clippy::explicit_write,
    clippy::indexing_slicing,
    reason = "a small program of its own, not part of a server"
)]

use std::{
    io::{BufRead, StdinLock, Write, stdin, stdout},
    process::exit,
    thread::sleep,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{fake_abilities, fake_prompt, fake_tools};

/// Holds the quirks that the agent should have, separated by commas.
pub const SWITCH: &str = "HUXFLUX_FAKE_AGENT";
/// Arguments that make a test binary run the agent.
pub const ARGUMENTS: [&str; 3] = ["fake_agent", "--exact", "--nocapture"];

#[macro_export]
macro_rules! fake_agent {
    () => {
        #[test]
        fn fake_agent() {
            $crate::fake_agent::run_if_asked();
        }
    };
}

pub fn run_if_asked() {
    if let Ok(quirks) = std::env::var(SWITCH) {
        // The test runner has already printed something on this line.
        writeln!(stdout()).unwrap();
        Agent {
            input: stdin().lock(),
            quirks,
            requests: 0,
            model: "small".into(),
            mode: "ask".into(),
            fast: false,
            running: None,
            session: Value::Null,
            prompt: Value::Null,
        }
        .run();
        exit(0);
    }
}

struct Agent {
    input: StdinLock<'static>,
    quirks: String,
    requests: u64,
    model: String,
    mode: String,
    fast: bool,
    /// The ID of the request that started the turn.
    running: Option<Value>,
    /// What it was given for this conversation.
    session: Value,
    prompt: Value,
}

/// Why the agent stopped waiting.
enum Heard {
    Message(String),
    Answer(Value),
    Stop,
}

impl Agent {
    fn has(&self, quirk: &str) -> bool {
        self.quirks.split(',').any(|known| known == quirk)
    }

    /// The MCP server it was given.
    fn server(&self) -> &Value {
        &self.session["mcpServers"][0]
    }

    fn run(&mut self) {
        while let Some(message) = self.read() {
            self.handle(&message);
        }
    }

    fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        if self.input.read_line(&mut line).unwrap() == 0 {
            if self.has("stays") {
                sleep(Duration::from_mins(1));
            }
            return None;
        }
        Some(serde_json::from_str(&line).unwrap())
    }

    fn send(message: &Value) {
        writeln!(stdout(), "{message}").unwrap();
    }

    fn reply(id: &Value, result: &Value) {
        Self::send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn fail(id: &Value, code: i64, message: &str) {
        Self::send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    fn update(session: &str, update: &Value) {
        let params = json!({ "sessionId": session, "update": update });
        Self::send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
    }

    fn say(text: &str) {
        let content = json!({ "type": "text", "text": text });
        Self::update("ses-1", &json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
    }

    fn settings(&self) -> Value {
        let models = json!([{ "value": "small", "name": "Small" }, { "value": "large", "name": "Large" }]);
        if self.has("no-settings") {
            return Value::Null;
        }
        let mut ways =
            vec![json!({ "value": "ask", "name": "Ask" }), json!({ "value": "edit", "name": "Edit" })];
        if self.model == "large" {
            ways.push(json!({ "value": "auto", "name": "Auto" }));
        }
        json!([
            { "id": "how", "category": "mode", "name": "Mode", "type": "select",
              "currentValue": self.mode, "options": ways },
            { "id": "the-model", "category": "model", "name": "Model", "type": "select",
              "currentValue": self.model, "options": models },
            { "id": "fast", "name": "Fast", "type": "boolean", "currentValue": self.fast },
        ])
    }

    fn handle(&mut self, message: &Value) {
        let (id, params) = (&message["id"], &message["params"]);
        if params["mcpServers"].is_array() {
            self.session = params.clone();
        }
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                if self.has("slow-start") {
                    sleep(Duration::from_mins(1));
                }
                Self::reply(id, &fake_abilities::described(|quirk| self.has(quirk)));
            }
            "session/new" if self.has("signed-out") => Self::fail(id, -32000, "Authentication required"),
            "session/new" => {
                Self::reply(id, &json!({ "sessionId": "ses-1", "configOptions": self.settings() }));
            }
            "session/resume" | "session/load" if params["sessionId"] != "ses-1" => {
                Self::fail(id, -32602, "No such session");
            }
            "session/resume" => Self::reply(id, &json!({ "configOptions": self.settings() })),
            "session/load" => {
                (0..500).for_each(|number| Self::say(&format!("old {number}")));
                Self::reply(id, &json!({ "configOptions": self.settings() }));
            }
            "session/set_config_option" => {
                let value = params["value"].as_str().unwrap_or_default();
                match params["configId"].as_str() {
                    Some("the-model") => value.clone_into(&mut self.model),
                    Some("how") if self.has("stubborn") => {}
                    Some("how") => value.clone_into(&mut self.mode),
                    Some("fast") => self.fast = params["value"].as_bool().unwrap(),
                    _ => {}
                }
                if self.model == "small" && self.mode == "auto" {
                    self.mode = "ask".into();
                }
                Self::reply(id, &json!({ "configOptions": self.settings() }));
            }
            "session/prompt" => {
                self.running = Some(id.clone());
                self.prompt = params["prompt"].clone();
                match fake_prompt::name(&params["prompt"]) {
                    Some(name) => self.name(&name),
                    None => self.turn(fake_prompt::script(&params["prompt"])),
                }
            }
            "_session/steering" => {
                assert_eq!(params["_meta"]["steering"]["idleBehavior"], "promptRequired");
                Self::reply(id, &json!({ "outcome": "promptRequired", "reason": "noRunningTurn" }));
            }
            _ => {}
        }
    }

    fn fact(&self, name: &str) -> Option<String> {
        match name {
            "model" => Some(self.model.clone()),
            "mode" => Some(self.mode.clone()),
            "folder" => Some(std::env::current_dir().unwrap().to_str().unwrap().into()),
            "tools" => Some(fake_tools::list(self.server())),
            "note" => Some(fake_prompt::note(&self.prompt).into()),
            "files" => Some(fake_prompt::files(&self.prompt)),
            "folders" => Some(self.session["additionalDirectories"].to_string()),
            "meta" => Some(self.session["_meta"].to_string()),
            "token" => Some(fake_tools::token(self.server()).into()),
            _ => None,
        }
    }

    /// Steps that never wait. Returns false for any other.
    fn act(&mut self, step: &str, rest: &str) -> bool {
        match step {
            "say" => {
                Self::say(rest);
            }
            "update" => {
                Self::update("ses-1", &serde_json::from_str(rest).unwrap());
            }
            "subagent" => {
                let update = json!({ "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": rest } });
                Self::update("ses-2", &update);
            }
            "flood" => {
                let count: u32 = rest.parse().unwrap();
                (0..count).for_each(|_| Self::say("x"));
            }
            "tool" => {
                let (name, arguments) = rest.split_once(' ').unwrap();
                Self::say(&fake_tools::call(self.server(), name, arguments));
            }
            "shell" => {
                Self::say(&fake_tools::shell(rest));
            }
            // For a test that looks for it where it should not be.
            "keep-token" => {
                std::fs::write(rest, fake_tools::token(self.server())).unwrap();
            }
            "change-mode" => {
                self.change_mode(rest);
            }
            _ => return false,
        }
        true
    }

    fn turn(&mut self, script: &str) {
        for line in script.lines() {
            let (step, rest) = line.split_once(' ').unwrap_or((line, ""));
            // Real agents have commands that start with a slash.
            if let Some(fact) = self.fact(step.trim_start_matches('/')) {
                Self::say(&fact);
                continue;
            }
            if self.act(step, rest) {
                continue;
            }
            let stopped = match step {
                "crash-with-token" => fake_tools::crash(fake_tools::token(self.server())),
                "wait" => self.hear("wait"),
                "wait-and-crash" => {
                    self.read();
                    fake_tools::crash(rest);
                }
                // As if the message came just after the turn ended.
                "wait-and-miss" => {
                    let message = self.read().unwrap();
                    self.handle(&message);
                    false
                }
                "ask-and-forget" => {
                    self.ask_permission_only(rest);
                    false
                }
                "ask" => self.ask_permission(rest),
                "withdraw" => {
                    self.ask_permission_only(rest);
                    let params = json!({ "requestId": format!("ask-{}", self.requests) });
                    Self::send(&json!({ "jsonrpc": "2.0", "method": "$/cancel_request", "params": params }));
                    false
                }
                "form" => {
                    let schema = json!({ "type": "object", "properties": { "name": { "type": "string" } } });
                    let params = json!({ "sessionId": "ses-1", "mode": "form", "message": rest,
                        "requestedSchema": schema });
                    self.request("elicitation/create", &params);
                    self.hear("answer")
                }
                "unknown" => {
                    self.request("fs/read_text_file", &json!({ "path": "/x" }));
                    self.hear("answer")
                }
                "end" => return self.end(&json!({ "stopReason": rest })),
                "fail" => return Self::fail(&self.running.take().unwrap(), -32603, rest),
                "crash" => {
                    fake_tools::crash(rest);
                }
                "hang" => loop {
                    sleep(Duration::from_mins(1));
                },
                // For messages that the hub words.
                _ if self.has("reads-prose") => false,
                other => panic!("the fake agent has no step called {other:?}"),
            };
            if stopped {
                if self.has("fails-when-stopped") {
                    return Self::fail(&self.running.take().unwrap(), -32603, "aborted");
                }
                return self.end(&json!({ "stopReason": "cancelled" }));
            }
        }
        self.end(&json!({ "stopReason": "end_turn" }));
    }

    fn name(&mut self, name: &str) {
        Self::update("ses-1", &json!({ "sessionUpdate": "usage_update", "used": 700, "size": 200_000 }));
        self.turn(&format!("say {name}"));
    }

    fn change_mode(&mut self, mode: &str) {
        mode.clone_into(&mut self.mode);
        let options = self.settings();
        Self::update("ses-1", &json!({ "sessionUpdate": "config_option_update", "configOptions": options }));
    }

    fn end(&mut self, result: &Value) {
        Self::reply(&self.running.take().unwrap(), result);
    }

    fn request(&mut self, method: &str, params: &Value) {
        self.requests += 1;
        let id = format!("ask-{}", self.requests);
        Self::send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    }

    fn ask_permission_only(&mut self, title: &str) {
        let options = json!([
            { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
            { "optionId": "no", "name": "Reject", "kind": "reject_once" },
        ]);
        let call = json!({ "toolCallId": "call-1", "title": title });
        let params = json!({ "sessionId": "ses-1", "toolCall": call, "options": options });
        self.request("session/request_permission", &params);
    }

    fn ask_permission(&mut self, title: &str) -> bool {
        self.ask_permission_only(title);
        self.hear("answer")
    }

    /// Waits for a message or an answer and repeats it. Returns whether the turn must stop.
    fn hear(&mut self, what: &str) -> bool {
        loop {
            match self.listen() {
                Heard::Stop if what == "wait" => return true,
                // ACP requires that open questions are answered when a turn is stopped.
                Heard::Stop => {
                    self.hear("answer");
                    return true;
                }
                Heard::Message(text) => {
                    Self::say(&format!("heard {text}"));
                    if what == "wait" {
                        return false;
                    }
                }
                Heard::Answer(answer) => {
                    Self::say(&format!("answer {answer}"));
                    return false;
                }
            }
        }
    }

    fn listen(&mut self) -> Heard {
        loop {
            let Some(message) = self.read() else { exit(0) };
            match message["method"].as_str() {
                Some("session/cancel") => return Heard::Stop,
                Some("_session/steering") => {
                    Self::reply(&message["id"], &json!({ "outcome": "injected" }));
                    self.prompt = message["params"]["prompt"].clone();
                    let (text, files) = (fake_prompt::text(&self.prompt), fake_prompt::files(&self.prompt));
                    return Heard::Message(format!("{text} {files}").trim_end().to_owned());
                }
                Some(_) => self.handle(&message),
                None if message["error"].is_object() => {
                    return Heard::Answer(message["error"]["code"].clone());
                }
                None => return Heard::Answer(message["result"].clone()),
            }
        }
    }
}
