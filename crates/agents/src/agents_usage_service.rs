use std::time::Duration;

use huxflux_kernel::{Result, Service};
use huxflux_store::Store;
use tokio::{sync::broadcast::error::RecvError, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::agents_usage_flow::continue_due;

/// A computer that was asleep notices within this time that a limit has reset.
const LONGEST_SLEEP: Duration = Duration::from_mins(1);

/// Continues agents when their usage limit resets. What waits is in the database, so a restart changes nothing.
pub struct UsageService {
    pub store: Store,
}

impl UsageService {
    /// Continues everyone whose limit has reset. Returns when the next one does.
    pub async fn step(&self) -> Result<Option<i64>> {
        self.store.write(continue_due).await
    }

    async fn sleep(&self, next: Option<i64>) {
        let Some(next) = next else { return std::future::pending().await };
        let left = next.saturating_sub(self.store.clock.now().as_millisecond()).max(1);
        sleep(Duration::from_millis(left.unsigned_abs()).min(LONGEST_SLEEP)).await;
    }
}

#[async_trait::async_trait]
impl Service for UsageService {
    fn name(&self) -> &'static str {
        "usage limits"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        loop {
            let next = self.step().await.unwrap_or_else(|error| {
                tracing::error!("continuing after a usage limit failed: {error}");
                Some(i64::MAX)
            });
            let changed = async {
                loop {
                    match events.recv().await {
                        Ok(event) if event.kind != "agent.limit_changed" => {}
                        Err(RecvError::Closed) => return std::future::pending().await,
                        _ => return,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = self.sleep(next) => {}
                () = changed => {}
            }
        }
    }
}
