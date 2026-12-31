use std::time::Duration;

use huxflux_artifacts::forget_removed_records;
use huxflux_files::Files;
use huxflux_kernel::{Result, Service};
use huxflux_store::Store;
use huxflux_web::forget_replies;
use huxflux_workspaces::forget_old_work;
use jiff::Timestamp;
use tokio::time::interval;
use tokio_util::sync::CancellationToken;

const HOUR_MS: i64 = 60 * 60 * 1000;
/// A client that was away for longer loads its data again.
const KEEP_EVENTS_MS: i64 = 7 * 24 * HOUR_MS;
/// Nobody repeats a request for this long.
const KEEP_REPLIES_MS: i64 = 24 * HOUR_MS;

/// Removes what is no longer needed, every hour.
pub(crate) struct Upkeep {
    pub(crate) store: Store,
    pub(crate) files: Files,
}

#[async_trait::async_trait]
impl Service for Upkeep {
    fn name(&self) -> &'static str {
        "upkeep"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut hourly = interval(Duration::from_hours(1));
        loop {
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                _ = hourly.tick() => {
                    // The next hour can do it instead, so this must not end the hub.
                    if let Err(error) = self.clean(Timestamp::now().as_millisecond()).await {
                        tracing::error!("removing old data failed: {error}");
                    }
                }
            }
        }
    }
}

impl Upkeep {
    async fn clean(&self, now_ms: i64) -> Result<()> {
        self.store.prune_events(now_ms - KEEP_EVENTS_MS).await?;
        self.store.write(move |tx| forget_replies(tx, now_ms - KEEP_REPLIES_MS)).await?;
        self.store.write(move |tx| forget_old_work(tx, now_ms)).await?;
        self.store.write(move |tx| forget_removed_records(tx, now_ms - KEEP_EVENTS_MS)).await?;
        self.files.remove_unused(&self.store, now_ms).await
    }
}

#[cfg(test)]
mod tests {
    use huxflux_files::{Limits, Who, save_file};
    use huxflux_kernel::Supervisor;
    use huxflux_store::NewEvent;

    use super::*;

    #[tokio::test]
    async fn old_events_and_unused_files_are_removed() {
        let folder = tempfile::tempdir().unwrap();
        let (store, service) = Store::open(
            &folder.path().join("hub.db"),
            &[
                huxflux_web::MIGRATIONS,
                huxflux_files::MIGRATIONS,
                huxflux_workspaces::MIGRATIONS,
                huxflux_artifacts::MIGRATIONS,
            ]
            .concat(),
        )
        .unwrap();
        let files = Files::open(&folder.path().join("files"), Limits::default()).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(1)).with(service).run(std::future::pending()));
        let event =
            || NewEvent { topic: "a:1".into(), kind: "a", actor: None, data: serde_json::Value::Null };
        store.write(move |tx| tx.publish(event())).await.unwrap();
        let storage = files.clone();
        let save = move |tx: &mut huxflux_store::Tx<'_>| {
            save_file(tx, &storage, b"a", Who::User, "a")?;
            huxflux_files::stop_using(tx, "a")
        };
        store.write(save).await.unwrap();
        let upkeep = Upkeep { store: store.clone(), files };
        for (days, left) in [(0, 2), (6, 1), (8, 0)] {
            upkeep.clean(Timestamp::now().as_millisecond() + days * 24 * HOUR_MS).await.unwrap();
            let count = "SELECT (SELECT count(*) FROM events) + (SELECT count(*) FROM files)";
            let found = store.read(|c| Ok(c.query_row(count, [], |row| row.get::<_, u32>(0))?)).await;
            assert_eq!(found.unwrap(), left, "after {days} days");
        }
    }
}
