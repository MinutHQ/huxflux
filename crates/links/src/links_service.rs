use std::time::Duration;

use huxflux_kernel::{Result, Service};
use tokio::{sync::broadcast::error::RecvError, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::links_desk::Links;

/// A computer that was asleep, or that has a new address at the relay, notices within this time.
const LONGEST_SLEEP: Duration = Duration::from_mins(1);
/// What can give this service something to do.
const KINDS: &[&str] = &["bot.", "talk.", "link.", "connection."];

/// Brings messages to bots, and keeps linked systems up to date.
pub struct LinksService(pub Links);

impl Links {
    /// Does everything that is due now. Returns when to look again.
    pub async fn work(&self) -> Result<Option<i64>> {
        let (messages, others) = tokio::join!(self.bring_messages(), self.keep_up());
        Ok([messages?, others?].into_iter().flatten().min())
    }
}

#[async_trait::async_trait]
impl Service for LinksService {
    fn name(&self) -> &'static str {
        "links"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let links = self.0;
        let store = links.web.store.clone();
        let mut events = store.subscribe();
        loop {
            let next = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                next = links.work() => next.map_err(|error| anyhow::anyhow!("{error}"))?,
            };
            let left = next.map(|next| next.saturating_sub(store.clock.now().as_millisecond()).max(1));
            let left = left.map_or(LONGEST_SLEEP, |left| Duration::from_millis(left.unsigned_abs()));
            let news = async {
                loop {
                    match events.recv().await {
                        Ok(event) if KINDS.iter().any(|kind| event.kind.starts_with(kind)) => return,
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => return,
                        Err(RecvError::Closed) => std::future::pending().await,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = news => {}
                () = sleep(left.min(LONGEST_SLEEP)) => {}
            }
        }
    }
}
