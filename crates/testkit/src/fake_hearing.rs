//! How the fake agent waits for messages and answers.

#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "a small program of its own, and a missing field gives null"
)]

use std::{
    io::stdin,
    process::exit,
    sync::mpsc::{Receiver, sync_channel},
    thread::spawn,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{fake_abilities, fake_agent::Agent, fake_prompt};

/// Why the agent stopped waiting.
enum Heard {
    Message(String),
    Answer(Value),
    Stop,
}

/// What the hub sends. Read apart from the agent's work, so that it can be stopped during a pause.
pub(crate) fn input() -> Receiver<Value> {
    let (sender, receiver) = sync_channel(64);
    spawn(move || {
        for line in stdin().lines() {
            let message = serde_json::from_str(&line.unwrap()).unwrap();
            if sender.send(message).is_err() {
                return;
            }
        }
    });
    receiver
}

impl Agent {
    /// Returns whether the turn must stop.
    pub(crate) fn pause(&mut self, milliseconds: u64) -> bool {
        let end = Instant::now() + Duration::from_millis(milliseconds);
        while let Ok(message) = self.input.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if message["method"] == "session/cancel" {
                return true;
            }
            self.early.push_back(message);
        }
        false
    }

    /// The milliseconds for each word, and the words.
    pub(crate) fn say_slowly(&mut self, rest: &str) -> bool {
        let (pace, text) = rest.split_once(' ').unwrap();
        for word in text.split_inclusive(' ') {
            Self::say(word);
            if self.pause(pace.parse().unwrap()) {
                return true;
            }
        }
        false
    }

    fn say_heard(&self, text: &str) {
        match self.words {
            Some(_) => Self::say(&format!("You wrote: {text} I take that into account.")),
            None => Self::say(&format!("heard {text}")),
        }
    }

    fn say_answer(&self, answer: &Value) {
        let text = match self.words {
            None => format!("answer {answer}"),
            Some(_) if answer["outcome"]["optionId"] == "yes" => "Thanks, I go on.".into(),
            Some(_) if answer["action"] == "accept" => format!("Thanks. You answered: {}.", answered(answer)),
            Some(_) => "All right, then I leave it.".into(),
        };
        Self::say(&text);
    }

    pub(crate) fn request(&mut self, method: &str, params: &Value) {
        self.requests += 1;
        let id = format!("ask-{}", self.requests);
        Self::send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    }

    /// `params` are sent exactly as they are.
    pub(crate) fn request_as_written(&mut self, method: &str, params: &str) {
        self.requests += 1;
        let id = format!("ask-{}", self.requests);
        Self::send_line(&format!(r#"{{"jsonrpc":"2.0","id":"{id}","method":"{method}","params":{params}}}"#));
    }

    pub(crate) fn ask_permission_only(&mut self, title: &str) {
        self.request("session/request_permission", &fake_abilities::permission(title));
    }

    pub(crate) fn ask_permission(&mut self, title: &str) -> bool {
        self.ask_permission_only(title);
        self.hear("answer")
    }

    /// Waits for a message or an answer and repeats it. Returns whether the turn must stop.
    pub(crate) fn hear(&mut self, what: &str) -> bool {
        loop {
            match self.listen() {
                Heard::Stop if what == "wait" => return true,
                // ACP requires that open questions are answered when a turn is stopped.
                Heard::Stop => {
                    self.hear("answer");
                    return true;
                }
                Heard::Message(text) => {
                    self.say_heard(&text);
                    if what == "wait" {
                        return false;
                    }
                }
                Heard::Answer(answer) => {
                    self.say_answer(&answer);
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

fn answered(answer: &Value) -> String {
    let fields = answer["content"].as_object().into_iter().flatten();
    let texts = fields.map(|(_, value)| value.as_str().map_or_else(|| value.to_string(), ToOwned::to_owned));
    texts.collect::<Vec<_>>().join(", ")
}
