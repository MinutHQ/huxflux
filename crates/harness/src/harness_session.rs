use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{CommandId, Error, RequestId, Result, check_setting, find_setting};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{
    acp_connection::{Answer, Connection, Incoming, WeakConnection, lock},
    acp_messages::{Abilities, STEER, UNKNOWN_METHOD, VERSION, abilities, initialize, text},
    harness_definition::Harness,
    harness_question::OpenQuestion,
    harness_transcript::{Ended, Output, Transcript},
};

/// The first start may download the program.
const START: Duration = Duration::from_mins(5);
const SHORT: Duration = Duration::from_secs(30);
const QUEUE: usize = 256;

#[derive(Clone, Debug, Default)]
pub struct Start {
    pub folder: PathBuf,
    /// The conversation to continue.
    pub session: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    ToThisTurn,
    /// No turn was running, so the agent did not get it.
    TooLate,
}

/// A conversation with a running agent. The program ends when this is dropped.
pub struct Session {
    id: String,
    abilities: Abilities,
    connection: Connection,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    in_turn: bool,
    stopping: bool,
    settings: Value,
    questions: HashMap<RequestId, OpenQuestion>,
}

impl Session {
    /// Keep reading the outputs while using the session, or both come to a halt. They end with the program.
    pub async fn start(harness: &Harness, start: Start) -> Result<(Self, mpsc::Receiver<Output>)> {
        let (connection, mut incoming) = Connection::open(harness, &start.folder)?;
        let answer = connection.request("initialize", initialize(), START).await?;
        if answer.get("protocolVersion").and_then(Value::as_u64) != Some(VERSION) {
            let text = format!("{} doesn't support version {VERSION} of ACP.", harness.title);
            return Err(Error::conflict("harness_too_new", text));
        }
        let abilities = abilities(&answer);
        let ready = async {
            let (id, settings) = open(&connection, abilities, &start).await?;
            let shared = Arc::new(Mutex::new(Shared { settings, ..Shared::default() }));
            let session = Self { id, abilities, connection: connection.clone(), shared };
            Ok::<_, Error>(session)
        };
        // Loading a conversation repeats all of it. We have that already.
        let session = without(&mut incoming, ready).await?;
        let (sender, outputs) = mpsc::channel(QUEUE);
        let first = Output::Settings(lock(&session.shared).settings.clone());
        drop(sender.send(first).await);
        let reader = Reader {
            session: session.id.clone(),
            connection: session.connection.downgrade(),
            shared: Arc::clone(&session.shared),
            transcript: Transcript::default(),
            outputs: sender,
        };
        tokio::spawn(reader.run(incoming));
        Ok((session, outputs))
    }

    /// Needed to continue this conversation later.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Starts a turn. `Output::Ended` tells how it went.
    pub async fn prompt(&self, message: &str) -> Result<()> {
        {
            let mut shared = lock(&self.shared);
            if shared.in_turn {
                return Err(Error::conflict(
                    "turn_running",
                    "The agent is still working on the last message.",
                ));
            }
            shared.in_turn = true;
            shared.stopping = false;
        }
        let params = json!({ "sessionId": self.id, "prompt": text(message) });
        let sent = self.connection.start_turn("session/prompt", params).await;
        if sent.is_err() {
            lock(&self.shared).in_turn = false;
        }
        sent
    }

    /// Adds a message to the running turn. `Output::Added` marks its place in what the agent says.
    pub async fn add(&self, command: CommandId, message: &str) -> Result<Added> {
        if !self.abilities.steer {
            let text = "This agent takes new messages only between turns.";
            return Err(Error::conflict("not_supported", text));
        }
        if !lock(&self.shared).in_turn {
            return Ok(Added::TooLate);
        }
        let params = json!({
            "sessionId": self.id,
            "prompt": text(message),
            // Otherwise it would start a turn that we don't know about.
            "_meta": { "steering": { "idleBehavior": "promptRequired" } },
        });
        let answer = self.connection.add_message(command, STEER, params, SHORT).await?;
        Ok(if was_added(&answer) { Added::ToThisTurn } else { Added::TooLate })
    }

    /// For a permission: `{"choice": "<optionId>"}`. For a form: `{"content": {…}}`, or `null` to decline.
    pub async fn answer(&self, question: RequestId, answer: &Value) -> Result<()> {
        let (request, answer) = {
            let mut shared = lock(&self.shared);
            let open = shared.questions.get(&question).ok_or_else(|| {
                Error::not_found("question_not_found", "The agent no longer waits for this answer.")
            })?;
            let answered = (open.request.clone(), open.answered(answer)?);
            shared.questions.remove(&question);
            answered
        };
        self.connection.answer(&request, answer).await
    }

    /// Asks the agent to stop. The turn is over when `Output::Ended` arrives.
    pub async fn stop(&self) -> Result<()> {
        let questions = {
            let mut shared = lock(&self.shared);
            if !shared.in_turn {
                return Ok(());
            }
            shared.stopping = true;
            std::mem::take(&mut shared.questions)
        };
        self.connection.notify("session/cancel", json!({ "sessionId": self.id })).await?;
        for question in questions.values() {
            self.connection.answer(&question.request, question.cancelled()).await?;
        }
        Ok(())
    }

    /// What can be set and what applies now, as the agent lists it.
    pub fn settings(&self) -> Value {
        lock(&self.shared).settings.clone()
    }

    /// Makes sure that all of these apply, or fails. By ID or category, such as `model` or `mode`.
    pub async fn apply(&self, settings: &BTreeMap<String, Value>) -> Result<()> {
        // One setting can decide what another offers, such as a model its modes. So this repeats while it helps.
        for _ in 0..=settings.len() {
            let (mut changed, mut failed) = (false, None);
            for (name, value) in settings {
                if find_setting(&self.settings(), name)
                    .is_ok_and(|setting| setting.get("currentValue") == Some(value))
                {
                    continue;
                }
                match self.set(name, value.clone()).await {
                    Ok(()) => changed = true,
                    Err(error) => failed = Some(error),
                }
            }
            if !changed {
                return failed.map_or(Ok(()), Err);
            }
        }
        Err(Error::conflict("settings_conflict", "The agent doesn't accept these settings together."))
    }

    /// Changes a setting, by ID or category.
    pub async fn set(&self, setting: &str, value: Value) -> Result<()> {
        let id = check_setting(&lock(&self.shared).settings, setting, &value)?;
        let kind = if value.is_boolean() { "boolean" } else { "select" };
        let params = json!({ "sessionId": self.id, "configId": id, "value": value, "type": kind });
        let mut answer = self.connection.request("session/set_config_option", params, SHORT).await?;
        if let Some(settings) = answer.get_mut("configOptions") {
            lock(&self.shared).settings = settings.take();
        }
        Ok(())
    }
}

/// Waits for the result and throws away what the agent sends until then.
async fn without<T>(incoming: &mut mpsc::Receiver<Incoming>, result: impl Future<Output = T>) -> T {
    let mut result = pin!(result);
    loop {
        tokio::select! {
            biased;
            Some(_) = incoming.recv() => {}
            result = &mut result => return result,
        }
    }
}

/// Returns the conversation's ID and its settings.
async fn open(connection: &Connection, abilities: Abilities, start: &Start) -> Result<(String, Value)> {
    let new = json!({ "cwd": start.folder, "mcpServers": [] });
    let Some(session) = &start.session else {
        let mut answer = connection.request("session/new", new, START).await?;
        let id = answer.get("sessionId").and_then(Value::as_str).map(ToOwned::to_owned);
        let id = id.ok_or_else(|| Error::conflict("harness_failed", "The agent did not start a session."))?;
        return Ok((id, take_settings(&mut answer)));
    };
    let method = match abilities {
        Abilities { resume: true, .. } => "session/resume",
        Abilities { load: true, .. } => "session/load",
        _ => {
            let text = "This agent can't continue an earlier conversation.";
            return Err(Error::conflict("session_lost", text));
        }
    };
    let params = json!({ "sessionId": session, "cwd": start.folder, "mcpServers": [] });
    let mut answer = connection.request(method, params, START).await.map_err(|error| match error.code() {
        "harness_failed" => Error::conflict("session_lost", error.message()),
        _ => error,
    })?;
    Ok((session.clone(), take_settings(&mut answer)))
}

fn take_settings(answer: &mut Value) -> Value {
    answer.get_mut("configOptions").map_or_else(|| json!([]), Value::take)
}

struct Reader {
    session: String,
    connection: WeakConnection,
    shared: Arc<Mutex<Shared>>,
    transcript: Transcript,
    outputs: mpsc::Sender<Output>,
}

impl Reader {
    async fn run(mut self, mut incoming: mpsc::Receiver<Incoming>) {
        while let Some(message) = incoming.recv().await {
            // Without it, the session was dropped.
            let Some(connection) = self.connection.upgrade() else { return };
            let output = match message {
                Incoming::Notice { method, params } => self.notice(&method, params),
                Incoming::Request { id, method, params } => {
                    self.request(&connection, id, &method, params).await
                }
                Incoming::MessageAnswered(message, answer) => {
                    if !self.message_answered(message.command, &answer).await {
                        return;
                    }
                    // The caller may have given up.
                    drop(message.caller.send(answer));
                    None
                }
                Incoming::TurnEnded(answer) => Some(self.turn_ended(match answer {
                    Ok(result) => how_it_ended(&result),
                    Err(problem) => Ended::Failed(connection.explain(&problem)),
                })),
            };
            drop(connection);
            if let Some(output) = output
                && self.outputs.send(output).await.is_err()
            {
                return;
            }
        }
        let in_turn = lock(&self.shared).in_turn;
        if in_turn && let Some(connection) = self.connection.upgrade() {
            let output = self.turn_ended(Ended::Failed(connection.ended()));
            drop(self.outputs.send(output).await);
        }
    }

    /// False if nobody reads the outputs any more.
    async fn message_answered(&mut self, command: CommandId, answer: &Answer) -> bool {
        if !answer.as_ref().is_ok_and(was_added) {
            return true;
        }
        self.transcript.message_added();
        self.outputs.send(Output::Added { command }).await.is_ok()
    }

    fn turn_ended(&mut self, ended: Ended) -> Output {
        self.transcript.turn_ended();
        let mut shared = lock(&self.shared);
        shared.in_turn = false;
        shared.questions.clear();
        // Some agents report an error when they are stopped.
        let ended = if shared.stopping && matches!(ended, Ended::Failed(_)) { Ended::Stopped } else { ended };
        Output::Ended(ended)
    }

    fn notice(&mut self, method: &str, mut params: Value) -> Option<Output> {
        match method {
            // Other sessions belong to agents that this agent started itself.
            "session/update" if params.get("sessionId").and_then(Value::as_str) == Some(&self.session) => {
                let output = self.transcript.read(params.get_mut("update")?.take());
                if let Some(Output::Settings(settings)) = &output {
                    lock(&self.shared).settings = settings.clone();
                }
                output
            }
            "$/cancel_request" => {
                let request = params.get("requestId")?;
                let mut shared = lock(&self.shared);
                let question = *shared.questions.iter().find(|(_, open)| open.request == *request)?.0;
                shared.questions.remove(&question);
                Some(Output::Withdrawn { question })
            }
            _ => None,
        }
    }

    async fn request(
        &self,
        connection: &Connection,
        id: Value,
        method: &str,
        mut params: Value,
    ) -> Option<Output> {
        let is_form = params.get("mode").and_then(Value::as_str) == Some("form");
        let mut take = |field: &str| params.get_mut(field).map(Value::take).unwrap_or_default();
        let (content, choices) = match method {
            "session/request_permission" => {
                let options = take("options");
                let ids = options.as_array().into_iter().flatten();
                let ids = ids.filter_map(|option| option.get("optionId")?.as_str().map(ToOwned::to_owned));
                let choices = Some(ids.collect());
                (json!({ "kind": "permission", "tool_call": take("toolCall"), "choices": options }), choices)
            }
            "elicitation/create" if is_form => {
                let form = json!({
                    "kind": "form",
                    "message": take("message"),
                    "schema": take("requestedSchema"),
                });
                (form, None)
            }
            _ => {
                // If this fails, the program has ended, and that is reported separately.
                drop(connection.refuse(&id, UNKNOWN_METHOD, "Not supported by Huxflux.").await);
                return None;
            }
        };
        let open = OpenQuestion { request: id, choices };
        let question = RequestId::generate();
        let too_late = {
            let mut shared = lock(&self.shared);
            if shared.stopping || !shared.in_turn {
                Some(open)
            } else {
                shared.questions.insert(question, open);
                None
            }
        };
        if let Some(open) = too_late {
            drop(connection.answer(&open.request, open.cancelled()).await);
            return None;
        }
        Some(Output::Asked { question, content })
    }
}

fn was_added(answer: &Value) -> bool {
    answer.get("outcome").and_then(Value::as_str) == Some("injected")
}

fn how_it_ended(result: &Value) -> Ended {
    match result.get("stopReason").and_then(Value::as_str) {
        Some("cancelled") => Ended::Stopped,
        Some("refusal") => Ended::Failed(Error::conflict("refused", "The agent refused to continue.")),
        Some("max_tokens" | "max_turn_requests") => {
            Ended::Failed(Error::conflict("limit_reached", "The agent reached its limit for one turn."))
        }
        _ => Ended::Finished,
    }
}
