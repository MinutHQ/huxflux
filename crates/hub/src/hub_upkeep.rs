use std::time::Duration;

use huxflux_kernel::{Result, Service};
use huxflux_store::Store;
use huxflux_web::forget_replies;
use jiff::Timestamp;
use tokio::time::interval;
use tokio_util::sync::CancellationToken;

const HOUR_MS: i64 = 60 * 60 * 1000;
/// A client that was away for longer loads its data again.
const KEEP_EVENTS_MS: i64 = 7 * 24 * HOUR_MS;
/// Nobody repeats a request for this long.
const KEEP_REPLIES_MS: i64 = 24 * HOUR_MS;

/// Removes what is no longer needed, every hour.
pub(crate) struct Upkeep(pub(crate) Store);

#[async_trait::async_trait]
impl Service for Upkeep {
    fn name(&self) -> &'static str {
        "upkeep"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut hourly = interval(Duration::from_secs(60 * 60));
        loop {
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                _ = hourly.tick() => {
                    // The next hour can do it instead, so this must not end the hub.
                    if let Err(error) = clean(&self.0, Timestamp::now().as_millisecond()).await {
                        tracing::error!("removing old events failed: {error}");
                    }
                }
            }
        }
    }
}

async fn clean(store: &Store, now_ms: i64) -> Result<()> {
    store.prune_events(now_ms - KEEP_EVENTS_MS).await?;
    store.write(move |tx| forget_replies(tx, now_ms - KEEP_REPLIES_MS)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::Supervisor;
    use huxflux_store::NewEvent;

    use super::*;

    #[tokio::test]
    async fn events_are_kept_for_a_week() {
        let folder = tempfile::tempdir().unwrap();
        let (store, service) = Store::open(&folder.path().join("hub.db"), huxflux_web::MIGRATIONS).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(1)).with(service).run(std::future::pending()));
        let event =
            || NewEvent { topic: "a:1".into(), kind: "a", actor: None, data: serde_json::Value::Null };
        store.write(move |tx| tx.publish(event())).await.unwrap();
        for (days, left) in [(6, 1), (8, 0)] {
            clean(&store, Timestamp::now().as_millisecond() + days * 24 * HOUR_MS).await.unwrap();
            let count = "SELECT count(*) FROM events";
            let found = store.read(|c| Ok(c.query_row(count, [], |row| row.get::<_, u32>(0))?)).await;
            assert_eq!(found.unwrap(), left, "after {days} days");
        }
    }
}
