use std::{
    collections::{BTreeMap, HashMap},
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{CommandId, Error, RequestId, Result, check_setting, find_setting, runs_command};
use huxflux_protocol::{LimitPool, OfferedCommand};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

use crate::{
    acp_connection::{Connection, Incoming, lock},
    acp_messages::{Abilities, STEER, VERSION, abilities, initialize},
    harness_commands::commands,
    harness_definition::Harness,
    harness_message::{COMPACT, Message},
    harness_opening::{START, Start, open},
    harness_question::OpenQuestion,
    harness_reader::{Reader, was_added},
    harness_transcript::{Output, Transcript},
    harness_usage::{QUOTA, limits},
};

const SHORT: Duration = Duration::from_secs(30);
const QUEUE: usize = 256;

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
pub(crate) struct Shared {
    pub(crate) in_turn: bool,
    pub(crate) stopping: bool,
    /// The turn is the user's command to make the conversation shorter.
    pub(crate) is_compacting: bool,
    pub(crate) settings: Value,
    /// Missing until the agent lists them.
    pub(crate) commands: watch::Sender<Option<Vec<OfferedCommand>>>,
    /// The end of the last turn, for `Start::fork_at`.
    pub(crate) cursor: Option<String>,
    pub(crate) questions: HashMap<RequestId, OpenQuestion>,
}

impl Session {
    /// Keep reading the outputs while using the session, or both come to a halt. They end with the program.
    pub async fn start(harness: &Harness, start: Start) -> Result<(Self, mpsc::Receiver<Output>)> {
        let (connection, mut incoming) = Connection::open(harness, &start)?;
        let answer = connection.request("initialize", initialize(), START).await?;
        if answer.get("protocolVersion").and_then(Value::as_u64) != Some(VERSION) {
            let text = format!("{} doesn't support version {VERSION} of ACP.", harness.title);
            return Err(Error::conflict("harness_too_new", text));
        }
        let abilities = abilities(&answer);
        let ready = async {
            let (id, settings) = open(&connection, harness, abilities, &start).await?;
            let shared = Arc::new(Mutex::new(Shared { settings, ..Shared::default() }));
            let session = Self { id, abilities, connection: connection.clone(), shared };
            Ok::<_, Error>(session)
        };
        // Loading a conversation repeats all of it. We have that already.
        let (session, Early { limits, commands }) = only_the_newest(&mut incoming, ready).await;
        let session = session?;
        let commands = commands.filter(|(from, _)| *from == session.id).map(|(_, commands)| commands);
        let (sender, outputs) = mpsc::channel(QUEUE);
        let first = Output::Settings(lock(&session.shared).settings.clone());
        let listed = commands.is_some().then_some(Output::Commands);
        lock(&session.shared).commands.send_replace(commands);
        for output in [Some(first), limits.map(Output::Limits), listed].into_iter().flatten() {
            drop(sender.send(output).await);
        }
        let reader = Reader {
            session: session.id.clone(),
            connection: session.connection.downgrade(),
            shared: Arc::clone(&session.shared),
            transcript: Transcript::default(),
            answer_tokens: harness.answer_tokens,
            has_counted: false,
            outputs: sender,
        };
        tokio::spawn(reader.run(incoming));
        Ok((session, outputs))
    }

    /// Needed to continue this conversation later.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether it can use an MCP server. If not, `Start::tools` had no effect.
    pub fn takes_tools(&self) -> bool {
        self.abilities.mcp_http
    }

    /// Starts a turn. `Output::Ended` tells how it went.
    pub async fn prompt(&self, message: impl Into<Message>) -> Result<()> {
        let message = message.into();
        let is_compacting = message.runs(COMPACT);
        let message = message.blocks(self.abilities.images).await?;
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
            shared.is_compacting = is_compacting;
        }
        let params = json!({ "sessionId": self.id, "prompt": message });
        let sent = self.connection.start_turn("session/prompt", params).await;
        if sent.is_err() {
            lock(&self.shared).in_turn = false;
        }
        sent
    }

    /// Adds a message to the running turn. `Output::Added` marks its place in what the agent says.
    pub async fn add(&self, command: CommandId, message: impl Into<Message>) -> Result<Added> {
        if !self.abilities.steer {
            let text = "This agent takes new messages only between turns.";
            return Err(Error::conflict("not_supported", text));
        }
        if !lock(&self.shared).in_turn {
            return Ok(Added::TooLate);
        }
        let message = message.into().blocks(self.abilities.images).await?;
        let params = json!({
            "sessionId": self.id,
            "prompt": message,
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

    /// The commands that a message can start with. Missing if the agent didn't list any yet.
    pub fn commands(&self) -> Option<Vec<OfferedCommand>> {
        lock(&self.shared).commands.borrow().clone()
    }

    /// Whether this text runs one of its commands. Agents list them just after they are ready, so this waits a while
    /// for the first list. `None` if there is still none.
    pub async fn runs(&self, text: &str, patience: Duration) -> Option<bool> {
        let mut listed = lock(&self.shared).commands.subscribe();
        let known = timeout(patience, listed.wait_for(Option::is_some)).await.ok()?.ok()?;
        Some(known.as_ref()?.iter().any(|command| runs_command(text, &command.name)))
    }

    /// The end of the last turn, to go on from there later with `Start::fork_at`. Missing if the agent can't do that.
    pub fn cursor(&self) -> Option<String> {
        lock(&self.shared).cursor.clone()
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
        let mut answer = self.connection.request_in_order("session/set_config_option", params, SHORT).await?;
        if let Some(settings) = answer.get_mut("configOptions") {
            lock(&self.shared).settings = settings.take();
        }
        Ok(())
    }
}

/// What counts of everything that the agent sent before it was ready.
#[derive(Default)]
struct Early {
    limits: Option<Vec<LimitPool>>,
    /// With the conversation that they are for.
    commands: Option<(String, Vec<OfferedCommand>)>,
}

/// Waits for the result and throws away what the agent sends until then, except the newest of what still applies.
async fn only_the_newest<T>(
    incoming: &mut mpsc::Receiver<Incoming>,
    result: impl Future<Output = T>,
) -> (T, Early) {
    let (mut result, mut early) = (pin!(result), Early::default());
    loop {
        tokio::select! {
            biased;
            Some(message) = incoming.recv() => match message {
                Incoming::Notice { method, params } if method == QUOTA => {
                    early.limits = limits(&params).or(early.limits);
                }
                Incoming::Notice { method, params } if method == "session/update" => {
                    let session = params.get("sessionId").and_then(Value::as_str).map(ToOwned::to_owned);
                    let commands = params.get("update").and_then(commands);
                    early.commands = session.zip(commands).or(early.commands);
                }
                _ => {}
            },
            result = &mut result => return (result, early),
        }
    }
}
