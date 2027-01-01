//! Commands of the user. Each is saved before it is sent, and sent with the same key until the hub has answered.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use hyper::{Method, StatusCode, header::HeaderName};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Mutex as Turn, watch},
    time::sleep,
};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    sdk_copies::Sealed,
    sdk_keys::{encode, random},
    sdk_problem::{Failure, Problem, Result},
    sdk_timing::Timing,
    sdk_ways::{Ask, Ways},
    sdk_work::Work,
};

const FILE: &str = "commands";
/// How far back a clock can be set without making the age of a command unknown.
const SET_BACK: Duration = Duration::from_hours(1);
/// A command that makes the hub fail each time isn't sent forever.
const MOST_ERRORS: u32 = 10;
/// A failure that no app has asked about.
const FORGOTTEN_AFTER: Duration = Duration::from_hours(7 * 24);
const KEY: HeaderName = HeaderName::from_static("idempotency-key");

/// A command that the hub hasn't carried out yet, or has refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub key: String,
    pub method: String,
    pub path: String,
    /// JSON.
    pub body: Option<String>,
    pub made_at_ms: i64,
    /// Since when the hub may have got it.
    tried_at_ms: Option<i64>,
    /// Why it won't be sent again. It stays in the list until the app forgets it.
    pub problem: Option<Problem>,
}

/// Their answers stay in memory, because an app can ask a moment after the answer came.
const MOST_DONE: usize = 100;

type Outcome = Option<Result<String>>;

struct Job {
    command: Command,
    outcome: watch::Sender<Outcome>,
    /// The command before it about the same thing.
    after: Option<watch::Receiver<Outcome>>,
    sending: Option<AbortOnDropHandle<()>>,
}

impl Job {
    fn is_carried_out(&self) -> bool {
        matches!(&*self.outcome.borrow(), Some(Ok(_)))
    }
}

pub(crate) struct Outbox {
    jobs: Mutex<Vec<Job>>,
    /// Locked while it writes, so that writes come one after the other, and the last has everything.
    has_ended: Turn<bool>,
    files: Sealed,
    ways: Arc<Ways>,
    work: Work,
    timing: Timing,
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

fn in_ms(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

fn unknown_outcome() -> Problem {
    let text = "Nobody knows whether the hub has done this. Look there before you do it again.";
    Problem::new("outcome_unknown", text)
}

fn unknown_command() -> Problem {
    Problem::new("command_not_found", "There is no such command any more.")
}

impl Outbox {
    /// Goes on with what wasn't sent before the app ended.
    pub(crate) async fn open(files: Sealed, ways: Arc<Ways>, work: Work, timing: Timing) -> Arc<Self> {
        let saved = files.read(FILE.into()).await;
        let saved: Vec<Command> =
            saved.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let this =
            Arc::new(Self { jobs: Mutex::default(), has_ended: Turn::default(), files, ways, work, timing });
        let oldest = now_ms() - in_ms(FORGOTTEN_AFTER);
        for command in saved {
            if command.problem.is_none() || command.made_at_ms > oldest {
                let (key, is_done) = (command.key.clone(), command.problem.is_some());
                this.add(command);
                if !is_done {
                    this.start(&key);
                }
            }
        }
        this
    }

    fn jobs(&self) -> MutexGuard<'_, Vec<Job>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, command: Command) {
        let done = command.problem.clone().map(Err);
        let mut jobs = self.jobs();
        let before = jobs.iter().rev().find(|job| job.command.path == command.path);
        let after = before.map(|job| job.outcome.subscribe());
        jobs.push(Job { command, outcome: watch::Sender::new(done), after, sending: None });
    }

    fn start(self: &Arc<Self>, key: &str) {
        let (this, sent) = (Arc::clone(self), key.to_owned());
        let sending = self.work.start(async move {
            let outcome = match this.work.run(Arc::clone(&this).deliver(sent.clone())).await {
                Ok(outcome) => outcome,
                // The hub may have got it.
                Err(_) => Err(unknown_outcome()),
            };
            this.finish(&sent, outcome).await;
        });
        self.change(key, |job| job.sending = Some(sending));
    }

    /// Returns its key once it is saved. Without room on the disk, it is sent all the same.
    pub(crate) async fn send(
        self: &Arc<Self>,
        method: &str,
        path: String,
        body: Option<String>,
    ) -> Result<String> {
        if Method::from_bytes(method.as_bytes()).is_err() || !path.starts_with("/v1/") {
            return Err(Problem::new("invalid_request", "This isn't a command of the API."));
        }
        if *self.has_ended.lock().await {
            return Err(Problem::new("closed", "This hub was removed."));
        }
        let key = encode(&random::<16>()?);
        let command = Command {
            key: key.clone(),
            method: method.into(),
            path,
            body,
            made_at_ms: now_ms(),
            tried_at_ms: None,
            problem: None,
        };
        self.add(command);
        self.save().await;
        self.start(&key);
        Ok(key)
    }

    async fn save(&self) {
        let has_ended = self.has_ended.lock().await;
        if *has_ended {
            return;
        }
        let Ok(text) = serde_json::to_vec(&self.commands()) else { return };
        if let Err(problem) = self.files.write(FILE.into(), text).await {
            tracing::warn!("a command may be lost if the app ends now: {problem}");
        }
    }

    fn change<T>(&self, key: &str, change: impl FnOnce(&mut Job) -> T) -> Option<T> {
        self.jobs().iter_mut().find(|job| job.command.key == key).map(change)
    }

    /// The inner result is that of the hub.
    async fn deliver(self: Arc<Self>, key: String) -> Result<Result<String>> {
        if let Some(Some(mut before)) = self.change(&key, |job| job.after.take()) {
            // Whether it worked or not, this one is next. It is gone if nobody waits for it any more.
            drop(before.wait_for(Option::is_some).await);
        }
        let (mut errors, mut failures) = (0, 0);
        loop {
            let Some(way) = self.ways.opened().await else { return Ok(Err(unknown_command())) };
            let Some(command) = self.change(&key, |job| job.command.clone()) else {
                return Ok(Err(unknown_command()));
            };
            if let Some(tried) = command.tried_at_ms {
                let age = now_ms() - tried;
                if age > in_ms(self.timing.remembered) || age < -in_ms(SET_BACK) {
                    return Ok(Err(unknown_outcome()));
                }
            } else {
                self.change(&key, |job| job.command.tried_at_ms = Some(now_ms()));
                self.save().await;
            }
            let method = Method::from_bytes(command.method.as_bytes()).map_err(Problem::internal)?;
            let mut ask = Ask::get(command.path).with(KEY, &key)?;
            (ask.method, ask.body) = (method, command.body.unwrap_or_default().into());
            match self.ways.ask_over(way, ask).await {
                Ok(answer) => return Ok(Ok(String::from_utf8_lossy(&answer).into_owned())),
                // The connection finds out what the user has to do, and then opens again.
                Err(Failure::Refused(StatusCode::UNAUTHORIZED, _)) => {}
                Err(Failure::Refused(_, problem)) if problem.code == "not_paired" => {}
                Err(failure) => {
                    let is_error =
                        matches!(&failure, Failure::Refused(status, _) if status.is_server_error());
                    errors += u32::from(is_error);
                    if !failure.can_pass() || errors >= MOST_ERRORS {
                        return Ok(Err(failure.into()));
                    }
                }
            }
            sleep(self.timing.wait_after(failures)).await;
            failures += 1;
        }
    }

    async fn finish(&self, key: &str, outcome: Result<String>) {
        {
            let mut jobs = self.jobs();
            let Some(job) = jobs.iter_mut().find(|job| job.command.key == key) else { return };
            job.command.problem = outcome.as_ref().err().cloned();
            job.outcome.send_replace(Some(outcome));
            let mut extra = jobs.iter().filter(|job| job.is_carried_out()).count().saturating_sub(MOST_DONE);
            jobs.retain(|job| {
                let is_extra = extra > 0 && job.is_carried_out();
                extra -= usize::from(is_extra);
                !is_extra
            });
        }
        self.save().await;
    }

    /// Sends and writes nothing more. What is saved stays.
    pub(crate) async fn end(&self) {
        *self.has_ended.lock().await = true;
        self.jobs().clear();
    }

    pub(crate) fn commands(&self) -> Vec<Command> {
        self.jobs().iter().filter(|job| !job.is_carried_out()).map(|job| job.command.clone()).collect()
    }

    /// The answer of the hub, and final.
    pub(crate) async fn outcome(&self, key: &str) -> Result<String> {
        let mut outcome = self.change(key, |job| job.outcome.subscribe()).ok_or_else(unknown_command)?;
        let outcome = outcome.wait_for(Option::is_some).await.map_err(|_| unknown_command())?;
        outcome.clone().unwrap_or_else(|| Err(unknown_command()))
    }

    /// The hub may have carried it out already.
    pub(crate) async fn forget(&self, key: &str) {
        let forgotten = {
            let mut jobs = self.jobs();
            jobs.iter().position(|job| job.command.key == key).map(|at| jobs.remove(at))
        };
        if forgotten.is_some() {
            self.save().await;
        }
    }
}
