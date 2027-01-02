use std::time::Duration;

use futures_util::future::join_all;
use huxflux_attention::Changes;
use huxflux_kernel::{Result, Service};
use huxflux_store::Store;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::{
    notifications_looking::Lookers,
    notifications_plan::{Job, claim, compare, is_outdated, settle},
    notifications_queries::current,
    notifications_store,
    notifications_way::{Failure, Ways},
};

/// Ways end earlier by themselves. This only keeps a faulty one from stopping all others.
const LONGEST_SEND: Duration = Duration::from_secs(8);
const AFTER_ERROR_MS: i64 = 60_000;

/// Finds out what is new and sends it.
pub struct Courier {
    store: Store,
    ways: Ways,
    lookers: Lookers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Worked,
    /// There is nothing to do before this time, or until something happens.
    WaitUntil(Option<i64>),
}

impl Courier {
    /// What an earlier hub was sending when it ended is not sent again.
    pub async fn start(store: Store, ways: Ways, lookers: Lookers) -> Result<Self> {
        store.write(|tx| notifications_store::assume_sent(tx.connection())).await?;
        Ok(Self { store, ways, lookers })
    }

    pub async fn step(&self) -> Result<Step> {
        let now_ms = self.store.clock.now().as_millisecond();
        let looked_at = self.lookers.now();
        let seen = looked_at.clone();
        let look = self.store.read(move |connection| {
            let is_outdated = is_outdated(connection, &current(connection, &seen, now_ms)?, now_ms)?;
            Ok((is_outdated, notifications_store::next_due(connection)?))
        });
        if let (false, next) = look.await? {
            return Ok(Step::WaitUntil(next));
        }
        let claimed = self.store.write(move |tx| {
            let current = current(tx.connection(), &looked_at, now_ms)?;
            compare(tx, &current)?;
            claim(tx, &current)
        });
        let sent = join_all(claimed.await?.into_iter().map(|job| self.send(job))).await;
        if !sent.is_empty() {
            let settled =
                self.store.write(|tx| sent.into_iter().try_for_each(|(id, result)| settle(tx, id, result)));
            settled.await?;
        }
        Ok(Step::Worked)
    }

    async fn send(&self, job: Job) -> (huxflux_kernel::NotificationId, Result<(), Failure>) {
        let sending = async {
            let way = self.ways.find(&job.way);
            // A plugin can bring it back, for example when the hub has just started.
            let way =
                way.map_err(|error| Failure::Later { message: error.message().into(), after_ms: None })?;
            way.send(&job.address, job.id, &job.content).await
        };
        let late = Failure::Later { message: "It took too long.".into(), after_ms: None };
        (job.id, timeout(LONGEST_SEND, sending).await.unwrap_or(Err(late)))
    }

    async fn wait(&self, until_ms: Option<i64>) {
        let Some(until_ms) = until_ms else { return std::future::pending().await };
        let left = until_ms - self.store.clock.now().as_millisecond();
        sleep(Duration::from_millis(u64::try_from(left).unwrap_or(0))).await;
    }
}

pub struct NotificationsService {
    pub store: Store,
    pub ways: Ways,
    pub lookers: Lookers,
}

#[async_trait::async_trait]
impl Service for NotificationsService {
    fn name(&self) -> &'static str {
        "notifications"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut changes = Changes::follow(&self.store);
        let courier = Courier::start(self.store, self.ways, self.lookers).await;
        let courier = courier.map_err(|error| anyhow::anyhow!("{error}"))?;
        while !stop.is_cancelled() {
            let until_ms = match courier.step().await {
                Ok(Step::Worked) => continue,
                Ok(Step::WaitUntil(until_ms)) => until_ms,
                Err(error) => {
                    tracing::error!("sending notifications failed: {error}");
                    Some(courier.store.clock.now().as_millisecond() + AFTER_ERROR_MS)
                }
            };
            tokio::select! {
                () = stop.cancelled() => {}
                () = courier.wait(until_ms) => {}
                () = courier.lookers.began() => {}
                next = changes.next() => if next.is_none() {
                    stop.cancelled().await;
                },
            }
        }
        Ok(())
    }
}
