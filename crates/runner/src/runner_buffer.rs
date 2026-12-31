//! What happened on this machine and the hub may not know yet. Kept on disk, in order.

use std::{collections::BTreeSet, path::Path};

use huxflux_kernel::{CommandId, Error, Result, Service, SpoolId, TurnId, WorkspaceId};
use huxflux_protocol::{
    COMMAND_DONE, COMMAND_FAILED, Failure, RUNNING, RunnerEvent, Running, TURN_ENDED, TURN_TEXT, TurnEnded,
    TurnStarted, TurnText, WORKSPACE_BROWSER, WORKSPACE_LINE, WORKSPACE_PUBLISHED, WorkspaceBrowser,
    WorkspaceLine, WorkspacePublished,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::runner_store::{self, KnownWorkspace};

const QUEUE: usize = 1024;
/// How many waiting events share one save, which is the slow part.
const MAX_BATCH: usize = 256;
/// Text for the same item that waits together is joined up to about this size.
const LONG_TEXT: usize = 16 * 1024;
const EVENTS_AT_ONCE: u32 = 256;

#[derive(Clone)]
pub(crate) struct Buffer {
    id: SpoolId,
    queue: mpsc::Sender<Request>,
    newest: watch::Receiver<u64>,
    has_room: watch::Receiver<bool>,
    /// The last event that the hub is known to have.
    acknowledged: watch::Receiver<u64>,
}

pub(crate) enum Write {
    Event {
        kind: &'static str,
        data: Value,
    },
    Text(TurnText),
    Reply {
        command: CommandId,
        result: Result<Value, Failure>,
    },
    /// Saved together, so what `Running` says always fits the events around it.
    Started {
        command: CommandId,
        turn: TurnId,
        started: TurnStarted,
    },
    Ended(TurnEnded),
    /// Skipped if the hub was told the same before.
    Line(WorkspaceLine),
    Published(WorkspacePublished),
    /// Skipped like `Line`.
    Browser(WorkspaceBrowser),
    Running,
}

type Ask = Box<dyn FnOnce(&Connection) + Send>;

enum Request {
    Write(Write),
    /// Answers once everything before it is saved.
    Ask(Ask),
    Acknowledge(u64),
    Stop,
}

/// Owns the buffer's file. Must be running for the runner to work.
pub struct BufferService {
    writer: Writer,
    queue: mpsc::Receiver<Request>,
    /// Weak, so that this service does not keep its own queue open.
    stop: mpsc::WeakSender<Request>,
}

struct Writer {
    connection: Connection,
    max_size: u64,
    size: u64,
    running: BTreeSet<TurnId>,
    text: Option<TurnText>,
    newest: watch::Sender<u64>,
    has_room: watch::Sender<bool>,
    acknowledged: watch::Sender<u64>,
}

impl Buffer {
    pub(crate) fn open(path: &Path, max_size: u64) -> anyhow::Result<(Self, BufferService)> {
        let connection = runner_store::open(path)?;
        // Browsers ended with the runner, whatever stopped it.
        let tx = connection.unchecked_transaction()?;
        for workspace in runner_store::with_browser(&tx)? {
            runner_store::save_browser(&tx, workspace, false)?;
            let closed = serde_json::to_string(&WorkspaceBrowser { workspace, is_open: false })?;
            runner_store::add_event(&tx, WORKSPACE_BROWSER, None, &closed)?;
        }
        tx.commit()?;
        let size = runner_store::size(&connection)?;
        let (newest, newest_seen) = watch::channel(runner_store::newest_event(&connection)?);
        let (has_room, room_seen) = watch::channel(size < max_size);
        let (acknowledged, acknowledged_seen) = watch::channel(0);
        let (sender, queue) = mpsc::channel(QUEUE);
        let stop = sender.downgrade();
        let id = runner_store::buffer_id(&connection)?;
        let writer = Writer {
            connection,
            max_size,
            size,
            running: BTreeSet::new(),
            text: None,
            newest,
            has_room,
            acknowledged,
        };
        let buffer = Self {
            id,
            queue: sender,
            newest: newest_seen,
            has_room: room_seen,
            acknowledged: acknowledged_seen,
        };
        Ok((buffer, BufferService { writer, queue, stop }))
    }

    pub(crate) fn id(&self) -> SpoolId {
        self.id
    }

    pub(crate) fn newest(&self) -> watch::Receiver<u64> {
        self.newest.clone()
    }

    /// Returns when the runner is stopping.
    pub(crate) async fn closed(&self) {
        self.queue.closed().await;
    }

    /// Something an agent says. Waits while the disk space for the buffer is used up, which pauses the agent.
    pub(crate) async fn say(&self, write: Write) -> Result<()> {
        self.has_room.clone().wait_for(|has_room| *has_room).await.map_err(|_| stopping())?;
        self.send(Request::Write(write)).await
    }

    /// Something the hub must know to make progress. Never waits for room.
    pub(crate) async fn add(&self, write: Write) -> Result<()> {
        self.send(Request::Write(write)).await
    }

    pub(crate) async fn acknowledge(&self, last_event: u64) -> Result<()> {
        self.send(Request::Acknowledge(last_event)).await
    }

    /// Waits until the hub has everything that was sent before this.
    pub(crate) async fn until_acknowledged(&self) -> Result<()> {
        let newest = self.ask(runner_store::newest_event).await?;
        let mut acknowledged = self.acknowledged.clone();
        acknowledged.wait_for(|last| *last >= newest).await.map_err(|_| stopping())?;
        Ok(())
    }

    pub(crate) async fn events_after(&self, seq: u64) -> Result<Vec<RunnerEvent>> {
        self.ask(move |connection| runner_store::events_after(connection, seq, EVENTS_AT_ONCE)).await
    }

    /// Runs `question` after everything that was sent before it is saved.
    pub(crate) async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        let ask = move |connection: &Connection| {
            // The one who asked may have gone away.
            reply.send(question(connection)).ok();
        };
        self.send(Request::Ask(Box::new(ask))).await?;
        Ok(answer.await.map_err(|_| stopping())??)
    }

    async fn send(&self, request: Request) -> Result<()> {
        self.queue.send(request).await.map_err(|_| stopping())
    }
}

impl BufferService {
    pub(crate) fn workspaces(&self) -> rusqlite::Result<Vec<(WorkspaceId, KnownWorkspace)>> {
        runner_store::workspaces(&self.writer.connection)
    }
}

fn stopping() -> Error {
    Error::conflict("stopping", "The runner is stopping.")
}

impl Writer {
    fn run(mut self, queue: &mut mpsc::Receiver<Request>) -> anyhow::Result<()> {
        let mut requests = Vec::with_capacity(MAX_BATCH);
        while queue.blocking_recv_many(&mut requests, MAX_BATCH) > 0 {
            let mut asks = Vec::new();
            let mut stop = false;
            self.connection.execute_batch("BEGIN IMMEDIATE")?;
            for request in requests.drain(..) {
                match request {
                    Request::Write(write) => self.write(write)?,
                    Request::Ask(ask) => asks.push(ask),
                    Request::Acknowledge(last_event) => {
                        self.acknowledged.send_replace(last_event);
                        self.size -=
                            runner_store::delete_events(&self.connection, last_event)?.min(self.size);
                    }
                    Request::Stop => stop = true,
                }
            }
            self.finish_text()?;
            self.connection.execute_batch("COMMIT")?;
            // Before the answers, or the hub could get an event that a new connection doesn't know of yet.
            let newest = runner_store::newest_event(&self.connection)?;
            self.newest.send_if_modified(|known| std::mem::replace(known, newest) != newest);
            for ask in asks {
                ask(&self.connection);
            }
            let has_room = self.size < self.max_size;
            self.has_room.send_if_modified(|known| std::mem::replace(known, has_room) != has_room);
            if stop {
                break;
            }
        }
        Ok(())
    }

    fn write(&mut self, write: Write) -> anyhow::Result<()> {
        if let Write::Text(more) = write {
            match &mut self.text {
                Some(text) if text.id == more.id && text.text.len() < LONG_TEXT => {
                    text.text.push_str(&more.text);
                }
                _ => {
                    self.finish_text()?;
                    self.text = Some(more);
                }
            }
            return Ok(());
        }
        self.finish_text()?;
        match write {
            Write::Text(_) => Ok(()),
            Write::Event { kind, data } => self.add(kind, None, &data),
            Write::Reply { command, result: Ok(data) } => self.add(COMMAND_DONE, Some(command), &data),
            Write::Reply { command, result: Err(failure) } => {
                self.add(COMMAND_FAILED, Some(command), &failure)
            }
            Write::Started { command, turn, started } => {
                self.running.insert(turn);
                self.add(COMMAND_DONE, Some(command), &started)
            }
            Write::Ended(ended) => {
                self.running.remove(&ended.turn);
                self.add(TURN_ENDED, None, &ended)
            }
            Write::Line(line) => {
                let data = serde_json::to_string(&line)?;
                if runner_store::save_line(&self.connection, line.workspace, &data)? {
                    self.add(WORKSPACE_LINE, None, &line)?;
                }
                Ok(())
            }
            Write::Published(work) => {
                let is_empty = work.other_lines.is_empty() && work.published.is_empty();
                let data = if is_empty { None } else { Some(serde_json::to_string(&work)?) };
                if runner_store::save_published(&self.connection, work.workspace, data.as_deref())? {
                    self.add(WORKSPACE_PUBLISHED, None, &work)?;
                }
                Ok(())
            }
            Write::Browser(browser) => {
                if runner_store::save_browser(&self.connection, browser.workspace, browser.is_open)? {
                    self.add(WORKSPACE_BROWSER, None, &browser)?;
                }
                Ok(())
            }
            Write::Running => {
                let running = Running { turns: self.running.iter().copied().collect() };
                self.add(RUNNING, None, &running)
            }
        }
    }

    fn finish_text(&mut self) -> anyhow::Result<()> {
        match self.text.take() {
            Some(text) => self.add(TURN_TEXT, None, &text),
            None => Ok(()),
        }
    }

    fn add(&mut self, kind: &str, command: Option<CommandId>, data: &impl Serialize) -> anyhow::Result<()> {
        let data = serde_json::to_string(data)?;
        runner_store::add_event(&self.connection, kind, command, &data)?;
        // SQLite counts characters, and so must this.
        self.size += u64::try_from(data.chars().count())?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Service for BufferService {
    fn name(&self) -> &'static str {
        "buffer"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let Self { writer, mut queue, stop: sender } = *self;
        let mut writer = tokio::task::spawn_blocking(move || writer.run(&mut queue));
        tokio::select! {
            result = &mut writer => return result?,
            () = stop.cancelled() => {}
        }
        if let Some(sender) = sender.upgrade() {
            // Fails only when the writer has already ended.
            sender.send(Request::Stop).await.ok();
        }
        writer.await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hub takes a machine that knows fewer events than it sent for one that lost its buffer.
    #[tokio::test]
    async fn an_event_is_never_newer_than_the_newest_one() {
        let home = tempfile::tempdir().unwrap();
        let (buffer, service) = Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
        let stop = CancellationToken::new();
        let service = tokio::spawn(Box::new(service).run(stop.clone()));
        for expected in 1..=1000 {
            buffer.add(Write::Running).await.unwrap();
            let events = buffer.events_after(expected - 1).await.unwrap();
            assert_eq!(events.last().unwrap().seq, expected);
            assert!(*buffer.newest().borrow() >= expected, "{expected}");
        }
        stop.cancel();
        service.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_browser_is_told_once_and_is_closed_after_a_crash() {
        let home = tempfile::tempdir().unwrap();
        let open = || Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
        let workspace = WorkspaceId::generate();
        let known = KnownWorkspace { system: "git".into(), folder: "/a".into(), follows_changes: false };
        let (_, mut service) = open();
        runner_store::save_workspace(&service.writer.connection, workspace, &known).unwrap();
        for is_open in [false, true, true] {
            service.writer.write(Write::Browser(WorkspaceBrowser { workspace, is_open })).unwrap();
        }
        let gone = WorkspaceBrowser { workspace: WorkspaceId::generate(), is_open: true };
        service.writer.write(Write::Browser(gone)).unwrap();
        let told = |service: &BufferService| {
            let events = runner_store::events_after(&service.writer.connection, 0, 10).unwrap();
            events.iter().map(|event| event.content().unwrap()).collect::<Vec<WorkspaceBrowser>>()
        };
        let [opened, closed] = [true, false].map(|is_open| WorkspaceBrowser { workspace, is_open });
        assert_eq!(told(&service), [opened]);
        drop(service);
        drop(open());
        let (buffer, service) = open();
        assert_eq!(told(&service), [opened, closed]);
        assert_eq!(*buffer.newest().borrow(), 2);
    }
}
