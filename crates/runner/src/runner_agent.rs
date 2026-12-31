//! One agent on this machine. A single task owns its program and its turn.

use std::{
    future::{Future, pending},
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use huxflux_harness::{Added, Ended, Message, Output, Session};
use huxflux_kernel::{AgentId, CommandId, EntryId, Error, Result, TurnId, WorkspaceId};
use huxflux_protocol::{
    AGENT_SETTINGS, AGENT_TITLE, AgentSettings, AgentTitle, Outcome, StartTurn, TURN_ASKED, TURN_CURSOR,
    TURN_ENTRY, TURN_SAVED, TURN_WITHDRAWN, TurnAsked, TurnCursor, TurnEnded, TurnEntry, TurnSaved,
    TurnStarted, TurnText, TurnWithdrawn,
};
use jiff::Timestamp;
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
    runner_files::{receive, receive_first},
    runner_processes::LOOK_AGAIN,
    runner_program::Program,
    runner_saves::save,
    runner_usage::{Usage, is_usage},
};

pub(crate) struct Agent {
    id: AgentId,
    tools: Arc<Tools>,
    known: Weak<Mutex<Known>>,
    open: Option<Program>,
    turn: Option<Turn>,
    request: Option<Request>,
    /// The harness and settings that the hub was told last.
    told: Option<(String, Value)>,
    usage: Usage,
    /// While no turn runs.
    close_at: Instant,
}

struct Turn {
    id: TurnId,
    folder: PathBuf,
    workspace: WorkspaceId,
    stop: CancellationToken,
    /// Whether the agent said or did anything.
    replied: bool,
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
            usage: Usage::default(),
            close_at: Instant::now(),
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
            output = Program::next(&mut self.open) => self.read(output).await?,
            result = finished(self.request.as_mut()) => {
                if let Some(Request { command, .. }) = self.request.take() {
                    self.tools.reply(command, result).await?;
                }
            }
            job = jobs.recv(), if self.request.is_none() => match job {
                Some(job) => self.begin(job).await?,
                None => return Ok(false),
            },
            () = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                if self.turn.is_none() && self.tools.processes.serves(self.id).await {
                    // With limits, the server would end together with the program.
                    self.close_at = Instant::now() + self.tools.setup.idle.clamp(LOOK_AGAIN.0, LOOK_AGAIN.1);
                    return Ok(true);
                }
                self.close().await?;
                return Ok(!self.leave(jobs));
            }
        }
        Ok(true)
    }

    fn deadline(&self) -> Option<Instant> {
        match &self.turn {
            Some(turn) => turn.stop_by,
            None => self.open.as_ref().map(|_| self.close_at),
        }
    }

    async fn begin(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Start { command, start, stop } => return self.start(command, *start, stop).await,
            Job::Input { command, turn, message } => match self.session_for(turn) {
                Ok((session, workspace)) => {
                    let tools = Arc::clone(&self.tools);
                    let result = Box::pin(async move {
                        let message = receive(&tools.setup, workspace, message).await?;
                        match session.add(command, message).await? {
                            Added::ToThisTurn => Ok(()),
                            Added::TooLate => Err(not_running()),
                        }
                    });
                    self.request = Some(Request { command, result });
                }
                Err(error) => self.tools.reply(command, Err::<(), _>(error)).await?,
            },
            Job::Answer { command, turn, question, answer } => match self.session_for(turn) {
                Ok((session, _)) => {
                    let result = Box::pin(async move { session.answer(question, &answer).await });
                    self.request = Some(Request { command, result });
                }
                Err(error) => self.tools.reply(command, Err::<(), _>(error)).await?,
            },
        }
        Ok(())
    }

    fn session_for(&self, turn: TurnId) -> Result<(Arc<Session>, WorkspaceId)> {
        match (&self.turn, &self.open) {
            (Some(current), Some(open)) if current.id == turn => {
                Ok((Arc::clone(&open.session), current.workspace))
            }
            _ => Err(not_running()),
        }
    }

    async fn start(&mut self, command: CommandId, start: StartTurn, stop: CancellationToken) -> Result<()> {
        let (tools, name) = (Arc::clone(&self.tools), start.turn.to_string());
        let (session, is_saved) = tokio::select! {
            biased;
            // Ends the program, if it was just starting.
            () = stop.cancelled() =>
                (Err(Error::conflict("stopped", "It was stopped before it started.")), false),
            both = async { tokio::join!(self.open(&start), save(&tools, start.workspace, &name)) } => both,
        };
        self.tell_settings().await?;
        // Before the new turn, so what was used until now isn't counted for it.
        for output in self.open.as_mut().map(|open| std::mem::take(&mut open.heard)).unwrap_or_default() {
            self.read(Some(output)).await?;
        }
        let (session, message) = match session {
            Ok(opened) => opened,
            Err(error) => {
                self.forget(start.turn);
                return self.tools.reply(command, Err::<(), _>(error)).await;
            }
        };
        let folder = PathBuf::from(&start.folder);
        self.tools.work.began(&folder, Timestamp::now());
        self.usage.began(start.turn);
        if let Some(open) = &self.open {
            open.started.works().await;
        }
        self.turn = Some(Turn {
            id: start.turn,
            folder,
            workspace: start.workspace,
            stop,
            replied: false,
            stop_by: None,
        });
        // Before the message, so that a crash here can't make the agent do it twice.
        let started = TurnStarted { session: Some(session.id().into()) };
        self.tools.buffer.add(Write::Started { command, turn: start.turn, started }).await?;
        self.tools.done(command).await?;
        if is_saved {
            let data = serde_json::to_value(TurnSaved { turn: start.turn })?;
            self.tools.buffer.add(Write::Event { kind: TURN_SAVED, data }).await?;
        }
        self.tell_notice(start.turn).await?;
        let message = self.open.as_mut().map(|open| open.worded(message)).unwrap_or_default();
        if let Err(error) = session.prompt(message).await {
            self.open = None;
            self.end(Outcome::Failed(failure(&error))).await?;
        }
        Ok(())
    }

    /// The program that is running, if it has this conversation. Otherwise a new one.
    async fn open(&mut self, start: &StartTurn) -> Result<(Arc<Session>, Message)> {
        let message = receive_first(&self.tools.setup, start).await?;
        if !self.open.as_ref().is_some_and(|open| open.fits(start)) {
            // The earlier program ends first.
            self.open = None;
            self.open = Some(Program::start(&self.tools, start).await?);
        }
        let Some(open) = &mut self.open else { return Err(not_running()) };
        open.apply(&start.settings).await?;
        Ok((Arc::clone(&open.session), message))
    }

    fn explained(&self, error: Error) -> Error {
        match &self.open {
            Some(open) => open.explained(error),
            None => error,
        }
    }

    async fn tell_notice(&mut self, turn: TurnId) -> Result<()> {
        let Some(text) = self.open.as_mut().and_then(|open| open.notice.take()) else { return Ok(()) };
        let content = json!({ "text": text });
        let entry = TurnEntry { turn, id: EntryId::generate(), kind: "notice".into(), content };
        let data = serde_json::to_value(entry)?;
        self.tools.buffer.add(Write::Event { kind: TURN_ENTRY, data }).await
    }

    async fn tell_title(&mut self, title: String) -> Result<()> {
        let data = serde_json::to_value(AgentTitle { agent: self.id, title })?;
        self.tools.buffer.add(Write::Event { kind: AGENT_TITLE, data }).await
    }

    async fn tell_settings(&mut self) -> Result<()> {
        let Some(open) = &self.open else { return Ok(()) };
        let now = (open.harness.clone(), open.session.settings());
        if self.told.as_ref() == Some(&now) {
            return Ok(());
        }
        let (harness, settings) = now.clone();
        let data = serde_json::to_value(AgentSettings { agent: self.id, harness, settings })?;
        self.told = Some(now);
        self.tools.buffer.add(Write::Event { kind: AGENT_SETTINGS, data }).await
    }

    async fn read(&mut self, output: Option<Output>) -> Result<()> {
        let Some(output) = output else {
            let why = self.explained(Error::conflict("harness_ended", "The agent ended."));
            self.open = None;
            return self.end(Outcome::Failed(failure(&why))).await;
        };
        if let Output::Title(title) = output {
            return self.tell_title(title).await;
        }
        if matches!(output, Output::Settings(_)) {
            // What it holds may be older than what applies now.
            return self.tell_settings().await;
        }
        if is_usage(&output) {
            let Some(open) = &self.open else { return Ok(()) };
            return self.usage.read(&self.tools, open, output).await;
        }
        // Agents may still say something after a turn. It belongs to nothing.
        let Some(current) = &mut self.turn else { return Ok(()) };
        current.replied |= matches!(output, Output::Text { .. } | Output::Entry { .. });
        let turn = current.id;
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
            Output::Tokens(_)
            | Output::Context(_)
            | Output::Limits(_)
            | Output::Settings(_)
            | Output::Title(_) => return Ok(()),
            Output::Ended(ended) => {
                return self
                    .end(match ended {
                        Ended::Finished => Outcome::Finished,
                        Ended::Stopped => Outcome::Stopped,
                        Ended::Failed(error) => Outcome::Failed(failure(&self.explained(error))),
                        Ended::UsageLimit { error, resets_at_ms } => {
                            Outcome::UsageLimit { message: error.message().into(), resets_at_ms }
                        }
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
        if let Some(mut open) = self.open.take() {
            while let Ok(output) = open.outputs.try_recv() {
                if is_usage(&output) {
                    self.usage.read(&self.tools, &open, output).await?;
                }
            }
            self.usage.tell_cost(&self.tools).await?;
        }
        if let Some(Request { command, .. }) = self.request.take() {
            self.tools.reply(command, Err::<(), _>(not_running())).await?;
        }
        self.end(Outcome::Stopped).await
    }

    async fn end(&mut self, outcome: Outcome) -> Result<()> {
        self.close_at = Instant::now() + self.tools.setup.idle;
        let Some(Turn { id, folder, replied, .. }) = self.turn.take() else { return Ok(()) };
        self.forget(id);
        if let Some(open) = &self.open {
            open.started.rests();
        }
        self.tools.work.ended(&folder, Timestamp::now());
        self.usage.tell(&self.tools).await?;
        if let Some(cursor) = self.open.as_ref().and_then(|open| open.session.cursor()) {
            let data = serde_json::to_value(TurnCursor { turn: id, cursor })?;
            self.tools.buffer.add(Write::Event { kind: TURN_CURSOR, data }).await?;
        }
        if matches!(outcome, Outcome::Failed(_)) && !replied {
            // It may never answer again. A new program notices if the conversation is gone.
            self.open = None;
        }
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

async fn asked_to_stop(turn: Option<&Turn>) {
    match turn {
        Some(Turn { stop, stop_by: None, .. }) => stop.cancelled().await,
        _ => pending().await,
    }
}

async fn finished(request: Option<&mut Request>) -> Result<()> {
    match request {
        Some(request) => request.result.as_mut().await,
        None => pending().await,
    }
}
