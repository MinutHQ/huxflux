//! Asks a connected machine something and waits for the answer. Nothing about it is saved.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_kernel::{Error, ErrorKind, MachineId, Result};
use huxflux_protocol::{Failure, HubMessage, LiveAnswer, LiveQuestion};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

/// Questions that wait to be sent to one machine.
const QUEUE: usize = 64;

/// What machines answer with, so that clients get the same codes from every version of the runner.
const FAILURES: [(ErrorKind, &str); 59] = [
    (ErrorKind::NotFound, "file_missing"),
    (ErrorKind::NotFound, "base_missing"),
    (ErrorKind::NotFound, "no_copy_on_machine"),
    (ErrorKind::NotFound, "repository_missing"),
    (ErrorKind::NotFound, "folder_missing"),
    (ErrorKind::Denied, "folder_closed"),
    (ErrorKind::Conflict, "repository_unreachable"),
    (ErrorKind::NotFound, "no_workspace"),
    (ErrorKind::NotFound, "workspace_missing"),
    (ErrorKind::NotFound, "terminal_not_found"),
    (ErrorKind::NotFound, "process_not_found"),
    (ErrorKind::NotFound, "server_not_found"),
    (ErrorKind::NotFound, "stream_closed"),
    (ErrorKind::Denied, "outside_workspace"),
    (ErrorKind::Denied, "hidden_file"),
    (ErrorKind::Denied, "linked_file"),
    (ErrorKind::Invalid, "invalid_path"),
    (ErrorKind::Invalid, "invalid_input"),
    (ErrorKind::Invalid, "not_a_folder"),
    (ErrorKind::Invalid, "not_a_file"),
    (ErrorKind::Invalid, "too_large"),
    (ErrorKind::Invalid, "unknown_question"),
    (ErrorKind::Conflict, "file_changed"),
    (ErrorKind::Conflict, "limits_unavailable"),
    (ErrorKind::Conflict, "not_supported"),
    (ErrorKind::Conflict, "process_stays"),
    (ErrorKind::Conflict, "terminal_ended"),
    (ErrorKind::Conflict, "operation_unfinished"),
    (ErrorKind::Conflict, "conflicts"),
    (ErrorKind::Conflict, "nothing_to_commit"),
    (ErrorKind::Conflict, "checks_failed"),
    (ErrorKind::Conflict, "checks_stopped"),
    (ErrorKind::Conflict, "checks_took_too_long"),
    (ErrorKind::Conflict, "commit_failed"),
    (ErrorKind::Conflict, "commit_running"),
    (ErrorKind::Conflict, "no_line"),
    (ErrorKind::Conflict, "no_address"),
    (ErrorKind::Conflict, "behind"),
    (ErrorKind::Conflict, "push_failed"),
    (ErrorKind::Conflict, "took_too_long"),
    (ErrorKind::Conflict, "work_not_saved"),
    (ErrorKind::Conflict, "not_in_control"),
    (ErrorKind::Conflict, "chrome_missing"),
    (ErrorKind::Conflict, "screen_busy"),
    (ErrorKind::Conflict, "screen_not_ready"),
    (ErrorKind::Limited, "too_many_viewers"),
    (ErrorKind::Limited, "too_many_terminals"),
    (ErrorKind::Limited, "too_many_questions"),
    (ErrorKind::Limited, "too_many_streams"),
    (ErrorKind::NotFound, "harness_missing"),
    (ErrorKind::NotFound, "unknown_harness"),
    (ErrorKind::Conflict, "accounts_unsupported"),
    (ErrorKind::Conflict, "no_sign_in"),
    (ErrorKind::Conflict, "no_sign_out"),
    (ErrorKind::Conflict, "sign_out_failed"),
    (ErrorKind::Conflict, "sign_in_required"),
    (ErrorKind::Conflict, "session_lost"),
    (ErrorKind::Conflict, "harness_failed"),
    (ErrorKind::Conflict, "harness_ended"),
];

/// The machines that are connected now. Copies are the same list.
#[derive(Clone, Debug, Default)]
pub struct Live(Arc<Lines>);

#[derive(Debug, Default)]
struct Lines {
    open: Mutex<HashMap<MachineId, Line>>,
    /// When the user last did something there by hand, or when it first connected to this hub.
    used: Mutex<HashMap<MachineId, i64>>,
}

#[derive(Clone, Debug)]
struct Line {
    connection: u64,
    calls: mpsc::Sender<Call>,
}

#[derive(Debug)]
pub(crate) struct Call {
    kind: &'static str,
    data: Value,
    reply: oneshot::Sender<LiveAnswer>,
}

/// One connection's end of it. Whoever still waits for an answer learns that the connection is gone when this is
/// dropped.
pub(crate) struct Calls {
    live: Live,
    machine: MachineId,
    connection: u64,
    incoming: mpsc::Receiver<Call>,
    open: HashMap<u64, oneshot::Sender<LiveAnswer>>,
    newest: u64,
}

impl Live {
    /// `patience` includes the time that the machine needs. An error of the machine keeps its code if it is known.
    pub async fn ask<T: DeserializeOwned>(
        &self,
        machine: MachineId,
        kind: &'static str,
        content: &(impl Serialize + Sync),
        patience: Duration,
    ) -> Result<T> {
        let calls = self.lines().get(&machine).map(|line| line.calls.clone()).ok_or_else(not_connected)?;
        let (reply, answer) = oneshot::channel();
        let call = Call { kind, data: serde_json::to_value(content)?, reply };
        let asked = async {
            calls.send(call).await.map_err(|_| not_connected())?;
            answer.await.map_err(|_| not_connected())
        };
        let answer = timeout(patience, asked).await.map_err(|_| {
            Error::conflict("machine_too_slow", "The machine didn't answer in time. Try again.")
        })??;
        match answer.failure {
            Some(failure) => Err(as_error(failure)),
            None => Ok(serde_json::from_value(answer.data)?),
        }
    }

    pub fn note_use(&self, machine: MachineId, now_ms: i64) {
        self.0.used.lock().unwrap_or_else(PoisonError::into_inner).insert(machine, now_ms);
    }

    /// Missing if it isn't connected.
    pub fn used_at(&self, machine: MachineId) -> Option<i64> {
        let is_connected = self.lines().contains_key(&machine);
        let used = self.0.used.lock().unwrap_or_else(PoisonError::into_inner);
        used.get(&machine).copied().filter(|_| is_connected)
    }

    pub(crate) fn connected(&self, machine: MachineId, connection: u64, now_ms: i64) -> Calls {
        self.0.used.lock().unwrap_or_else(PoisonError::into_inner).entry(machine).or_insert(now_ms);
        let (calls, incoming) = mpsc::channel(QUEUE);
        self.lines().insert(machine, Line { connection, calls });
        Calls { live: self.clone(), machine, connection, incoming, open: HashMap::new(), newest: 0 }
    }

    fn lines(&self) -> std::sync::MutexGuard<'_, HashMap<MachineId, Line>> {
        self.0.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Calls {
    pub(crate) async fn next(&mut self) -> HubMessage {
        loop {
            // The list has the other end until this is dropped or replaced. After that, nothing comes any more.
            let Some(Call { kind, data, reply }) = self.incoming.recv().await else {
                std::future::pending::<()>().await;
                continue;
            };
            // Those whose client has given up.
            self.open.retain(|_, waiting| !waiting.is_closed());
            if reply.is_closed() {
                continue;
            }
            self.newest += 1;
            self.open.insert(self.newest, reply);
            return HubMessage::Ask(LiveQuestion { id: self.newest, kind: kind.into(), data });
        }
    }

    pub(crate) fn answered(&mut self, answer: LiveAnswer) {
        if let Some(reply) = self.open.remove(&answer.id) {
            // Fails if the client has given up.
            reply.send(answer).ok();
        }
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        let mut lines = self.live.lines();
        // A newer connection has taken its place.
        if lines.get(&self.machine).is_some_and(|line| line.connection == self.connection) {
            lines.remove(&self.machine);
        }
    }
}

fn not_connected() -> Error {
    Error::conflict("machine_not_connected", "The machine isn't connected to the hub now.")
}

fn as_error(Failure { code, message }: Failure) -> Error {
    let known = FAILURES.iter().find(|(_, known)| *known == code);
    let (kind, code) = known.copied().unwrap_or((ErrorKind::Conflict, "machine_failed"));
    Error::new(kind, code, message)
}
