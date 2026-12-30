//! The only code that changes the database. Runs on its own thread.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

use huxflux_kernel::{Error, Result};
use huxflux_protocol::Event;
use jiff::Timestamp;
use rusqlite::Connection;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::{
    clock::Clock,
    events::{self, NewEvent},
};

/// How many waiting jobs share one transaction. Saving to disk is the slow part, so sharing it is fast.
const MAX_BATCH: usize = 256;

pub struct Tx<'a> {
    connection: &'a Connection,
    now: Timestamp,
    events: Vec<Event>,
}

impl Tx<'_> {
    pub fn connection(&self) -> &Connection {
        self.connection
    }

    /// The same for all rows and events of this change.
    pub fn now(&self) -> Timestamp {
        self.now
    }

    /// Subscribers see the event once it and the change are saved.
    pub fn publish(&mut self, event: NewEvent) -> Result<()> {
        self.events.push(events::insert(self.connection, self.now, event)?);
        Ok(())
    }
}

pub(crate) enum Message {
    Job(Job),
    Stop,
}

pub(crate) type Job = Box<dyn FnOnce(&mut Tx<'_>) -> Outcome + Send>;

type Reply = Box<dyn FnOnce(Option<&str>) + Send>;

pub(crate) struct Outcome {
    keep: bool,
    /// Called once the batch is saved, or with the reason why it could not be.
    reply: Reply,
}

pub(crate) fn job<T: Send + 'static>(
    work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    reply: oneshot::Sender<Result<T>>,
) -> Job {
    Box::new(move |tx| {
        let result = catch_unwind(AssertUnwindSafe(|| work(tx)))
            .unwrap_or_else(|_| Err(Error::internal(anyhow::anyhow!("a database write panicked"))));
        Outcome {
            keep: result.is_ok(),
            reply: Box::new(move |failure| {
                let result = match failure {
                    Some(reason) => Err(Error::internal(anyhow::anyhow!("could not save: {reason}"))),
                    None => result,
                };
                // The caller may have gone away. The change stays saved.
                reply.send(result).ok();
            }),
        }
    })
}

/// Runs until it is told to stop, after finishing everything queued before that.
pub(crate) fn run(
    connection: &Connection,
    queue: &mut mpsc::Receiver<Message>,
    published: &broadcast::Sender<Arc<Event>>,
    clock: &Clock,
) -> anyhow::Result<()> {
    let mut messages = Vec::with_capacity(MAX_BATCH);
    while queue.blocking_recv_many(&mut messages, MAX_BATCH) > 0 {
        let mut stop = false;
        let mut jobs = Vec::with_capacity(messages.len());
        for message in messages.drain(..) {
            match message {
                Message::Job(job) if !stop => jobs.push(job),
                Message::Job(_) => {}
                Message::Stop => stop = true,
            }
        }
        run_batch(connection, jobs, published, clock)?;
        if stop {
            break;
        }
    }
    Ok(())
}

/// Returns an error only if the connection can no longer be trusted.
fn run_batch(
    connection: &Connection,
    jobs: Vec<Job>,
    published: &broadcast::Sender<Arc<Event>>,
    clock: &Clock,
) -> anyhow::Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    connection.execute_batch("BEGIN IMMEDIATE")?;
    let mut tx = Tx { connection, now: clock.now(), events: Vec::new() };
    let mut replies = Vec::with_capacity(jobs.len());
    for job in jobs {
        let events_before = tx.events.len();
        connection.execute_batch("SAVEPOINT job")?;
        tx.now = clock.now();
        let outcome = job(&mut tx);
        if !outcome.keep {
            connection.execute_batch("ROLLBACK TO job")?;
            tx.events.truncate(events_before);
        }
        connection.execute_batch("RELEASE job")?;
        replies.push(outcome.reply);
    }
    let failure = connection.execute_batch("COMMIT").err().map(|error| error.to_string());
    if failure.is_none() {
        for event in tx.events {
            // Fails only when nobody is subscribed.
            published.send(Arc::new(event)).ok();
        }
    } else if !connection.is_autocommit() {
        connection.execute_batch("ROLLBACK")?;
    }
    for reply in replies {
        reply(failure.as_deref());
    }
    Ok(())
}
