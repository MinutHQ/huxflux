//! One agent on this machine. A single task owns its program and its turn.

use std::{
    collections::BTreeMap,
    future::{Future, pending},
    pin::{Pin, pin},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use huxflux_harness::{Added, Ended, Output, Session, Start};
use huxflux_kernel::{AgentId, CommandId, EntryId, Error, Result, TurnId};
use huxflux_protocol::{
    AGENT_SETTINGS, AgentSettings, Outcome, StartTurn, TURN_ASKED, TURN_ENTRY, TURN_WITHDRAWN, TurnAsked,
    TurnEnded, TurnEntry, TurnStarted, TurnText, TurnWithdrawn,
};
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    runner_agents::{Job, Known, not_running},
    runner_buffer::Write,
    runner_commands::{Tools, failure, lock},
    runner_tools::tool_server,
};

pub(crate) struct Agent {
    id: AgentId,
    tools: Arc<Tools>,
    known: Weak<Mutex<Known>>,
    open: Option<Open>,
    turn: Option<Turn>,
    request: Option<Request>,
    /// The settings that the hub was told last.
    told: Option<Value>,
    idle_since: Instant,
}

/// A program that is running.
struct Open {
    harness: String,
    folder: String,
    session: Arc<Session>,
    outputs: mpsc::Receiver<Output>,
    settings: BTreeMap<String, Value>,
    tools: Vec<String>,
    /// Something the user should know about this program.
    notice: Option<String>,
}

struct Turn {
    id: TurnId,
    stop: CancellationToken,
    /// Set once it has been asked to stop. Then the program is ended.
    stop_by: Option<Instant>,
}

/// Something the program must answer. Its output is read in the meantime, or it could not get to it.
struct Request {
    command: CommandId,
    result: Pin<Box<dyn Future<Output = Result<()>> + Send>>,
}

impl Agent {
    pub(crate) fn new(id: AgentId, tools: Arc<Tools>, known: Weak<Mutex<Known>>) -> Self {
        Self {
            id,
            tools,
            known,
            open: None,
            turn: None,
            request: None,
            told: None,
            idle_since: Instant::now(),
        }
    }

    pub(crate) async fn run(mut self, mut jobs: mpsc::Receiver<Job>) {
        // Fails only when the runner is stopping.
        while let Ok(true) = self.step(&mut jobs).await {}
    }

    async fn step(&mut self, jobs: &mut mpsc::Receiver<Job>) -> Result<bool> {
        let deadline = self.deadline();
        tokio::select! {
            // In this order, a job never meets a program that has already ended.
            biased;
            () = asked_to_stop(self.turn.as_ref()) => self.stop().await,
            output = next(&mut self.open) => self.read(output).await?,
            result = finished(self.request.as_mut()) => {
                if let Some(Request { command, .. }) = self.request.take() {
                    self.tools.reply(command, result).await?;
                }
            }
            job = jobs.recv(), if self.request.is_none() => match job {
                Some(job) => self.begin(job).await?,
                None => return Ok(false),
            },
            () = wait_until(deadline) => {
                self.close().await?;
                return Ok(!self.leave(jobs));
            }
        }
        Ok(true)
    }

    fn deadline(&self) -> Option<Instant> {
        match &self.turn {
            Some(turn) => turn.stop_by,
            None => self.open.as_ref().map(|_| self.idle_since + self.tools.setup.idle),
        }
    }

    async fn begin(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Start { command, start, stop } => return self.start(command, start, stop).await,
            Job::Input { command, turn, text } => match self.session_for(turn) {
                Ok(session) => {
                    let result = Box::pin(async move {
                        match session.add(command, &text).await? {
                            Added::ToThisTurn => Ok(()),
                            Added::TooLate => Err(not_running()),
                        }
                    });
                    self.request = Some(Request { command, result });
                }
                Err(error) => self.tools.reply(command, Err::<(), _>(error)).await?,
            },
            Job::Answer { command, turn, question, answer } => match self.session_for(turn) {
                Ok(session) => {
                    let result = Box::pin(async move { session.answer(question, &answer).await });
                    self.request = Some(Request { command, result });
                }
                Err(error) => self.tools.reply(command, Err::<(), _>(error)).await?,
            },
        }
        Ok(())
    }

    fn session_for(&self, turn: TurnId) -> Result<Arc<Session>> {
        match (&self.turn, &self.open) {
            (Some(current), Some(open)) if current.id == turn => Ok(Arc::clone(&open.session)),
            _ => Err(not_running()),
        }
    }

    async fn start(&mut self, command: CommandId, start: StartTurn, stop: CancellationToken) -> Result<()> {
        let session = tokio::select! {
            biased;
            // Ends the program, if it was just starting.
            () = stop.cancelled() => Err(Error::conflict("stopped", "It was stopped before it started.")),
            session = self.open(&start) => session,
        };
        self.tell_settings().await?;
        let session = match session {
            Ok(session) => session,
            Err(error) => {
                self.forget(start.turn);
                return self.tools.reply(command, Err::<(), _>(error)).await;
            }
        };
        self.turn = Some(Turn { id: start.turn, stop, stop_by: None });
        // Before the message, so that a crash here can't make the agent do it twice.
        let started = TurnStarted { session: Some(session.id().into()) };
        self.tools.buffer.add(Write::Started { command, turn: start.turn, started }).await?;
        self.tools.done(command).await?;
        self.tell_notice(start.turn).await?;
        if let Err(error) = session.prompt(&start.message.text).await {
            self.open = None;
            self.end(Outcome::Failed(failure(&error))).await?;
        }
        Ok(())
    }

    /// The program that is running, if it has this conversation. Otherwise a new one.
    async fn open(&mut self, start: &StartTurn) -> Result<Arc<Session>> {
        if !self.has_open(start) {
            self.open = None;
            self.open = Some(start_program(&self.tools, start).await?);
        }
        let Some(open) = &mut self.open else { return Err(not_running()) };
        open.settings.clone_from(&start.settings);
        apply(open).await?;
        Ok(Arc::clone(&open.session))
    }

    fn has_open(&self, start: &StartTurn) -> bool {
        self.open.as_ref().is_some_and(|open| {
            open.harness == start.harness
            && open.folder == start.folder
            && open.tools == start.tools
            && Some(open.session.id()) == start.session.as_deref()
            // Only a new program goes back to what the harness itself would choose.
            && open.settings.keys().all(|name| start.settings.contains_key(name))
        })
    }

    async fn tell_notice(&mut self, turn: TurnId) -> Result<()> {
        let Some(text) = self.open.as_mut().and_then(|open| open.notice.take()) else { return Ok(()) };
        let content = json!({ "text": text });
        let entry = TurnEntry { turn, id: EntryId::generate(), kind: "notice".into(), content };
        let data = serde_json::to_value(entry)?;
        self.tools.buffer.add(Write::Event { kind: TURN_ENTRY, data }).await
    }

    async fn tell_settings(&mut self) -> Result<()> {
        let Some(open) = &self.open else { return Ok(()) };
        let settings = open.session.settings();
        if self.told.as_ref() == Some(&settings) {
            return Ok(());
        }
        let data = serde_json::to_value(AgentSettings { agent: self.id, settings: settings.clone() })?;
        self.told = Some(settings);
        self.tools.buffer.add(Write::Event { kind: AGENT_SETTINGS, data }).await
    }

    async fn read(&mut self, output: Option<Output>) -> Result<()> {
        let Some(output) = output else {
            self.open = None;
            return self
                .end(Outcome::Failed(failure(&Error::conflict("harness_ended", "The agent ended."))))
                .await;
        };
        if matches!(output, Output::Settings(_)) {
            // What it holds may be older than what applies now.
            return self.tell_settings().await;
        }
        // Agents may still say something after a turn. It belongs to nothing.
        let Some(turn) = self.turn.as_ref().map(|turn| turn.id) else { return Ok(()) };
        let write = match output {
            Output::Text { id, text } => Write::Text(TurnText { turn, id, text }),
            Output::Entry { id, kind, content } => {
                let data = serde_json::to_value(TurnEntry { turn, id, kind: kind.into(), content })?;
                Write::Event { kind: TURN_ENTRY, data }
            }
            Output::Added { command } => {
                // Now, because the hub places the message where it finds this reply.
                if self.request.take_if(|request| request.command == command).is_some() {
                    self.tools.reply(command, Ok(())).await?;
                }
                return Ok(());
            }
            Output::Asked { question, content } => {
                let data = serde_json::to_value(TurnAsked { turn, question, content })?;
                Write::Event { kind: TURN_ASKED, data }
            }
            Output::Withdrawn { question } => {
                let data = serde_json::to_value(TurnWithdrawn { turn, question })?;
                Write::Event { kind: TURN_WITHDRAWN, data }
            }
            Output::Usage(_) | Output::Settings(_) => return Ok(()),
            Output::Ended(ended) => {
                return self
                    .end(match ended {
                        Ended::Finished => Outcome::Finished,
                        Ended::Stopped => Outcome::Stopped,
                        Ended::Failed(error) => Outcome::Failed(failure(&error)),
                    })
                    .await;
            }
        };
        self.tools.buffer.say(write).await
    }

    async fn stop(&mut self) {
        let grace = self.tools.setup.grace;
        if let Some(turn) = &mut self.turn {
            turn.stop_by = Some(Instant::now() + grace);
        }
        if let Some(open) = &self.open {
            // If this fails, the program is ended when the time is up.
            timeout(grace.min(Duration::from_secs(5)), open.session.stop()).await.ok();
        }
    }

    /// Ends the program: it was idle for long, or it did not stop when asked.
    async fn close(&mut self) -> Result<()> {
        self.open = None;
        if let Some(Request { command, .. }) = self.request.take() {
            self.tools.reply(command, Err::<(), _>(not_running())).await?;
        }
        self.end(Outcome::Stopped).await
    }

    async fn end(&mut self, outcome: Outcome) -> Result<()> {
        self.idle_since = Instant::now();
        let Some(Turn { id, .. }) = self.turn.take() else { return Ok(()) };
        self.forget(id);
        self.tools.buffer.add(Write::Ended(TurnEnded { turn: id, outcome })).await
    }

    /// An idle agent takes no memory. False if there is work after all.
    fn leave(&self, jobs: &mpsc::Receiver<Job>) -> bool {
        let Some(known) = self.known.upgrade() else { return true };
        let mut known = lock(&known);
        // Jobs are added under the same lock, so none can slip in here.
        let is_idle = jobs.is_empty();
        if is_idle {
            known.agents.remove(&self.id);
        }
        is_idle
    }

    fn forget(&self, turn: TurnId) {
        if let Some(known) = self.known.upgrade() {
            lock(&known).turns.remove(&turn);
        }
    }
}

async fn start_program(tools: &Tools, start: &StartTurn) -> Result<Open> {
    let harness = tools.harness(&start.harness).await?;
    let server = tool_server(tools, start).await?;
    let has_server = server.is_some();
    let options =
        Start { folder: start.folder.clone().into(), session: start.session.clone(), tools: server };
    let (session, outputs) = Session::start(&harness, options).await?;
    let lacks_tools = has_server && !session.takes_tools();
    let notice = lacks_tools.then(|| format!("{} can't use the tools of Huxflux.", harness.title));
    Ok(Open {
        harness: start.harness.clone(),
        folder: start.folder.clone(),
        session: Arc::new(session),
        outputs,
        settings: BTreeMap::new(),
        tools: start.tools.clone(),
        notice,
    })
}

/// Between turns, so what the program says meanwhile belongs to nothing. It must be read all the same.
async fn apply(open: &mut Open) -> Result<()> {
    let mut applying = pin!(open.session.apply(&open.settings));
    loop {
        tokio::select! {
            biased;
            Some(_) = open.outputs.recv() => {}
            result = &mut applying => return result,
        }
    }
}

async fn asked_to_stop(turn: Option<&Turn>) {
    match turn {
        Some(Turn { stop, stop_by: None, .. }) => stop.cancelled().await,
        _ => pending().await,
    }
}

async fn next(open: &mut Option<Open>) -> Option<Output> {
    match open {
        Some(open) => open.outputs.recv().await,
        None => pending().await,
    }
}

async fn finished(request: Option<&mut Request>) -> Result<()> {
    match request {
        Some(request) => request.result.as_mut().await,
        None => pending().await,
    }
}

async fn wait_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}
