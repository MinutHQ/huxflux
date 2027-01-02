//! Messages to and from one agent program, as lines of JSON.

use std::{
    collections::HashMap,
    io,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
    time::Duration,
};

use huxflux_kernel::{CommandId, Error, Result, Token};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};

use crate::{
    acp_messages::{FORM, Message, NOT_FOUND, Problem, SIGN_IN_REQUIRED, USAGE_LIMIT},
    harness_definition::Harness,
    harness_opening::{Launch, SESSION_LOST, Start},
    harness_question::field_order,
};

const QUEUE: usize = 64;
/// How long a program may take to end by itself before it is killed.
const GOODBYE: Duration = Duration::from_secs(5);
const STUCK: Duration = Duration::from_secs(30);
const LAST_WORDS: Duration = Duration::from_secs(1);

pub(crate) type Answer = std::result::Result<Value, Problem>;

/// What the agent sends on its own, and answers whose place among that matters. In the order it was sent.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// Only a form has `fields`, in their order.
    Request {
        id: Value,
        method: String,
        params: Value,
        fields: Vec<String>,
    },
    Notice {
        method: String,
        params: Value,
    },
    TurnEnded(Answer),
    MessageAnswered(SentMessage, Answer),
    Answered(oneshot::Sender<Answer>, Answer),
}

/// A message for a running turn, and who waits for the agent's answer to it.
#[derive(Debug)]
pub(crate) struct SentMessage {
    pub(crate) command: CommandId,
    pub(crate) caller: oneshot::Sender<Answer>,
}

enum Waiting {
    Caller(oneshot::Sender<Answer>),
    CallerInOrder(oneshot::Sender<Answer>),
    Turn,
    Message(SentMessage),
}

#[derive(Clone)]
pub(crate) struct Connection {
    title: String,
    sign_in: Option<String>,
    writer: mpsc::Sender<String>,
    waiting: Arc<Mutex<Requests>>,
    last_problem: Arc<Mutex<String>>,
}

/// Doesn't keep the program running.
pub(crate) struct WeakConnection {
    title: String,
    sign_in: Option<String>,
    writer: mpsc::WeakSender<String>,
    waiting: Arc<Mutex<Requests>>,
    last_problem: Arc<Mutex<String>>,
}

impl WeakConnection {
    pub(crate) fn upgrade(&self) -> Option<Connection> {
        Some(Connection {
            title: self.title.clone(),
            sign_in: self.sign_in.clone(),
            writer: self.writer.upgrade()?,
            waiting: Arc::clone(&self.waiting),
            last_problem: Arc::clone(&self.last_problem),
        })
    }
}

#[derive(Default)]
struct Requests {
    next: u64,
    closed: bool,
    open: HashMap<u64, Waiting>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn command(harness: &Harness, launch: Option<&Launch>) -> Command {
    let mut command;
    if let Some(Launch { program, arguments, environment }) = launch {
        command = Command::new(program);
        command.args(arguments).env_clear().envs(environment);
    } else {
        command = Command::new(&harness.program);
        command.args(&harness.arguments).envs(&harness.environment);
    }
    command
}

impl Connection {
    /// The token for the tools is hidden in everything the program says. The program ends when the connection and all its copies are dropped.
    pub(crate) fn open(
        harness: &Harness,
        Start { folder, tools, launch, process, .. }: &Start,
    ) -> Result<(Self, mpsc::Receiver<Incoming>)> {
        let secret = tools.as_ref().map(|server| server.token.clone());
        let mut child = command(harness, launch.as_ref())
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound if folder.is_dir() => {
                    let text =
                        format!("{} needs {}, which is not installed.", harness.title, harness.program);
                    Error::not_found("harness_missing", text)
                }
                io::ErrorKind::NotFound => {
                    Error::not_found("workspace_missing", "The workspace's folder is gone.")
                }
                _ => error.into(),
            })?;
        if let (Some(process), Some(id)) = (process, child.id()) {
            process.store(id, Ordering::Release);
        }
        let (writer, lines) = mpsc::channel(QUEUE);
        let (sender, incoming) = mpsc::channel(QUEUE);
        let connection = Self {
            title: harness.title.clone(),
            sign_in: harness.sign_in.clone(),
            writer,
            waiting: Arc::default(),
            last_problem: Arc::default(),
        };
        let (Some(input), Some(output), Some(problems)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Error::internal(io::Error::other("the program has no input or output")));
        };
        tokio::spawn(write_lines(input, lines, child));
        let problems =
            tokio::spawn(remember_last(problems, Arc::clone(&connection.last_problem), secret.clone()));
        tokio::spawn(read_messages(output, problems, Arc::clone(&connection.waiting), sender, secret));
        Ok((connection, incoming))
    }

    pub(crate) fn downgrade(&self) -> WeakConnection {
        WeakConnection {
            title: self.title.clone(),
            sign_in: self.sign_in.clone(),
            writer: self.writer.downgrade(),
            waiting: Arc::clone(&self.waiting),
            last_problem: Arc::clone(&self.last_problem),
        }
    }

    pub(crate) async fn request(&self, method: &str, params: Value, limit: Duration) -> Result<Value> {
        let (sender, answer) = oneshot::channel();
        self.send_request(method, &params, Waiting::Caller(sender)).await?;
        self.wait(answer, limit).await
    }

    /// The answer comes after the reader has read everything that was sent before it.
    pub(crate) async fn request_in_order(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value> {
        let (sender, answer) = oneshot::channel();
        self.send_request(method, &params, Waiting::CallerInOrder(sender)).await?;
        self.wait(answer, limit).await
    }

    /// The reader gets the answer first, as `Incoming::MessageAnswered`.
    pub(crate) async fn add_message(
        &self,
        command: CommandId,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value> {
        let (caller, answer) = oneshot::channel();
        self.send_request(method, &params, Waiting::Message(SentMessage { command, caller })).await?;
        self.wait(answer, limit).await
    }

    async fn wait(&self, answer: oneshot::Receiver<Answer>, limit: Duration) -> Result<Value> {
        match timeout(limit, answer).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(problem))) => Err(self.explain(&problem)),
            Ok(Err(_)) => Err(self.ended()),
            Err(_) => {
                let text = format!("{} did not answer in time.", self.title);
                Err(Error::conflict("took_too_long", text))
            }
        }
    }

    /// The answer arrives as `Incoming::TurnEnded`, after everything that was sent before it.
    pub(crate) async fn start_turn(&self, method: &str, params: Value) -> Result<()> {
        self.send_request(method, &params, Waiting::Turn).await
    }

    async fn send_request(&self, method: &str, params: &Value, waiting: Waiting) -> Result<()> {
        let id = {
            let mut requests = lock(&self.waiting);
            if requests.closed {
                drop(requests);
                return Err(self.ended());
            }
            requests.next += 1;
            let id = requests.next;
            requests.open.insert(id, waiting);
            id
        };
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await
    }

    pub(crate) async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params })).await
    }

    pub(crate) async fn answer(&self, id: &Value, result: Value) -> Result<()> {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result })).await
    }

    pub(crate) async fn refuse(&self, id: &Value, code: i64, message: &str) -> Result<()> {
        let error = json!({ "code": code, "message": message });
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "error": error })).await
    }

    async fn send(&self, message: &Value) -> Result<()> {
        self.writer.send(format!("{message}\n")).await.map_err(|_| self.ended())
    }

    pub(crate) fn explain(&self, problem: &Problem) -> Error {
        if problem.code == SIGN_IN_REQUIRED {
            let how = self.sign_in.as_ref().map(|command| format!(" Run `{command}` there."));
            let text = format!("Sign in to {} on its machine first.{}", self.title, how.unwrap_or_default());
            return Error::conflict("sign_in_required", text);
        }
        if problem.code == USAGE_LIMIT {
            let text = format!("The usage limit of {} is reached. It said: {}", self.title, problem.message);
            return Error::conflict("usage_limit", text);
        }
        if problem.code == NOT_FOUND {
            let text =
                format!("{} no longer has this conversation. It said: {}", self.title, problem.message);
            return Error::conflict(SESSION_LOST, text);
        }
        Error::conflict("harness_failed", format!("{} said: {}", self.title, problem.message))
    }

    pub(crate) fn ended(&self) -> Error {
        let last = lock(&self.last_problem).clone();
        let text = format!("{} stopped working. {last}", self.title);
        Error::conflict("harness_ended", text.trim_end())
    }
}

/// Owns the program. When nobody can send any more, its input is closed, which tells it to end.
async fn write_lines(mut input: ChildStdin, mut lines: mpsc::Receiver<String>, mut child: Child) {
    while let Some(line) = lines.recv().await {
        // A program that has stopped reading must not keep us from ending it.
        if !matches!(timeout(STUCK, input.write_all(line.as_bytes())).await, Ok(Ok(()))) {
            break;
        }
    }
    drop(input);
    lines.close();
    // If it is still running after this, it is killed when `child` is dropped.
    drop(timeout(GOODBYE, child.wait()).await);
}

async fn read_messages(
    output: ChildStdout,
    problems: JoinHandle<()>,
    waiting: Arc<Mutex<Requests>>,
    sender: mpsc::Sender<Incoming>,
    secret: Option<Token>,
) {
    let mut lines = BufReader::new(output).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = hide(line, secret.as_ref());
        // Some programs print other things too, such as a notice about an update.
        let Ok(message) = serde_json::from_str::<Message>(&line) else { continue };
        let incoming = match (message.method, message.id) {
            (Some(method), Some(id)) => {
                let fields = if method == FORM { field_order(&line) } else { Vec::new() };
                Incoming::Request { id, method, params: message.params, fields }
            }
            (Some(method), None) => Incoming::Notice { method, params: message.params },
            (None, id) => {
                let answer = message.error.map_or(Ok(message.result), Err);
                let id = id.as_ref().and_then(Value::as_u64);
                let request = id.and_then(|id| lock(&waiting).open.remove(&id));
                match request {
                    Some(Waiting::Turn) => Incoming::TurnEnded(answer),
                    Some(Waiting::Message(message)) => Incoming::MessageAnswered(message, answer),
                    Some(Waiting::CallerInOrder(caller)) => Incoming::Answered(caller, answer),
                    Some(Waiting::Caller(caller)) => {
                        // The caller may have given up.
                        drop(caller.send(answer));
                        continue;
                    }
                    None => continue,
                }
            }
        };
        if sender.send(incoming).await.is_err() {
            break;
        }
    }
    // What it printed last may explain why it ended.
    drop(timeout(LAST_WORDS, problems).await);
    // Everyone still waiting is told that no answer will come.
    let mut requests = lock(&waiting);
    requests.closed = true;
    requests.open.clear();
}

fn hide(line: String, secret: Option<&Token>) -> String {
    match secret {
        Some(secret) if line.contains(secret.reveal()) => line.replace(secret.reveal(), "(hidden)"),
        _ => line,
    }
}

async fn remember_last(problems: ChildStderr, last: Arc<Mutex<String>>, secret: Option<Token>) {
    let mut lines = BufReader::new(problems).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = hide(line, secret.as_ref());
        if !line.trim().is_empty() {
            line.trim().clone_into(&mut lock(&last));
        }
    }
}
