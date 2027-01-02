use std::{collections::BTreeMap, time::Duration};

use huxflux_files::Files;
use huxflux_kernel::{ConnectionId, Error, Result, Service};
use huxflux_store::Store;
use tokio::{
    sync::broadcast::error::RecvError,
    task::{Id, JoinSet},
    time::sleep,
};
use tokio_util::sync::CancellationToken;

use crate::{
    connections_callbacks_calls::tell_state,
    connections_callbacks_model::Callback,
    connections_callbacks_store as callbacks,
    connections_outbound::Outbound,
    connections_webhooks_calls::{say_goodbye, sweep, tell_event},
    connections_webhooks_model::Webhook,
    connections_webhooks_store as webhooks,
};

/// A computer that was asleep notices within this time that a call is due.
const LONGEST_SLEEP: Duration = Duration::from_mins(1);
/// Calls at the same time. One receiver that is slow holds up neither the others of its owner nor those of others.
const MOST_AT_ONCE: usize = 64;
const MOST_OF_ONE_CONNECTION: usize = 8;
const MOST_OF_ONE_WEBHOOK: u32 = 2;

#[derive(Clone)]
pub(crate) struct Around {
    pub(crate) store: Store,
    pub(crate) files: Files,
    pub(crate) outbound: Outbound,
}

/// Calls the addresses that outside agents want to be called at. What is due is in the database, so a restart
/// loses nothing. A receiver can get the same news twice.
pub struct CallbacksService(Around);

enum Job {
    State(Box<Callback>),
    Event { owner: ConnectionId, webhook: String, message: String },
    Goodbye(Box<Webhook>),
}

type Key = (String, String);

impl Job {
    fn owner(&self) -> ConnectionId {
        match self {
            Self::State(one) => one.connection,
            Self::Event { owner, .. } => *owner,
            Self::Goodbye(webhook) => webhook.interest.connection,
        }
    }

    fn key(&self) -> Key {
        match self {
            Self::State(one) => (one.request.to_string(), one.id.clone()),
            Self::Event { webhook, message, .. } => (webhook.clone(), message.clone()),
            Self::Goodbye(webhook) => (webhook.id.clone(), String::new()),
        }
    }

    async fn run(self, around: Around) -> Result<()> {
        match self {
            Self::State(one) => tell_state(&around, *one).await,
            Self::Event { webhook, message, .. } => tell_event(&around, webhook, message).await,
            Self::Goodbye(webhook) => say_goodbye(&around, &webhook).await,
        }
    }
}

/// The calls that are being made. If the hub stops, they end, and are made again after its start.
#[derive(Default)]
struct Running {
    calls: JoinSet<Result<()>>,
    known: BTreeMap<Id, (ConnectionId, Key)>,
}

impl Running {
    fn has_place(&self, job: &Job) -> bool {
        let (owner, key) = (job.owner(), job.key());
        let own = self.known.values().filter(|(one, _)| *one == owner).count();
        self.known.len() < MOST_AT_ONCE
            && own < MOST_OF_ONE_CONNECTION
            && self.known.values().all(|(_, one)| *one != key)
    }

    fn start(&mut self, around: &Around, job: Job) {
        let known = (job.owner(), job.key());
        let id = self.calls.spawn(job.run(around.clone())).id();
        self.known.insert(id, known);
    }

    /// `None` if there is none.
    async fn ended(&mut self) -> Option<Result<()>> {
        let ended = self.calls.join_next_with_id().await?;
        let id = ended.as_ref().map_or_else(tokio::task::JoinError::id, |(id, _)| *id);
        self.known.remove(&id);
        Some(ended.map_err(Error::internal).and_then(|(_, done)| done))
    }
}

impl CallbacksService {
    pub fn new(store: Store, files: Files, outbound: Outbound) -> Self {
        Self(Around { store, files, outbound })
    }

    /// Makes every call that is due, and waits for them. Returns when the next one is due.
    pub async fn step(&self) -> Result<Option<i64>> {
        let mut running = Running::default();
        loop {
            let next = self.start(&mut running).await?;
            match running.ended().await {
                Some(done) => done?,
                None => return Ok(next),
            }
        }
    }

    /// Starts what is due and has a place. Returns when to look again.
    async fn start(&self, running: &mut Running) -> Result<Option<i64>> {
        for webhook in sweep(&self.0).await? {
            running.start(&self.0, Job::Goodbye(Box::new(webhook)));
        }
        let now_ms = self.0.store.clock.now().as_millisecond();
        let read = self.0.store.read(move |connection| {
            let mut due: Vec<_> = callbacks::due(connection, now_ms)?
                .into_iter()
                .map(|one| Job::State(Box::new(one)))
                .collect();
            let events = webhooks::due(connection, now_ms, MOST_OF_ONE_WEBHOOK)?;
            let events = events.into_iter();
            due.extend(events.map(|(owner, webhook, message)| Job::Event { owner, webhook, message }));
            let next = [callbacks::next_due(connection, now_ms)?, webhooks::next_due(connection, now_ms)?];
            Ok((due, next.into_iter().flatten().min()))
        });
        let (due, next) = read.await?;
        for job in due {
            if running.has_place(&job) {
                running.start(&self.0, job);
            }
        }
        Ok(next)
    }

    async fn sleep(&self, next: Option<i64>) {
        let Some(next) = next else { return std::future::pending().await };
        let left = next.saturating_sub(self.0.store.clock.now().as_millisecond()).max(1);
        sleep(Duration::from_millis(left.unsigned_abs()).min(LONGEST_SLEEP)).await;
    }
}

#[async_trait::async_trait]
impl Service for CallbacksService {
    fn name(&self) -> &'static str {
        "callbacks"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before the first look, so that nothing falls in between.
        let mut events = self.0.store.subscribe();
        let mut running = Running::default();
        loop {
            let next = self.start(&mut running).await.unwrap_or_else(|error| {
                tracing::error!("calling outside agents failed: {error}");
                Some(i64::MAX)
            });
            let changed = async {
                loop {
                    match events.recv().await {
                        Ok(event) if !event.topic.starts_with("connection:") => {}
                        Err(RecvError::Closed) => return std::future::pending().await,
                        _ => return,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = self.sleep(next) => {}
                () = changed => {}
                Some(done) = running.ended() => if let Err(error) = done {
                    // What failed is still due, and nobody is helped by trying it again at once.
                    tracing::error!("calling an outside agent failed: {error}");
                    tokio::select! {
                        () = stop.cancelled() => return Ok(()),
                        () = sleep(LONGEST_SLEEP) => {}
                    }
                },
            }
        }
    }
}
