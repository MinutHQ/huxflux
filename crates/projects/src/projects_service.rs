use huxflux_kernel::Service;
use huxflux_protocol::Event;
use huxflux_store::{Replay, Store, current_seq};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::{
    projects_reactions::{catch_up, matters, react, tell_leaders},
    projects_store,
};

/// Events read from the database at once.
const PAGE: u32 = 500;

/// Follows what happens and lets projects react to it. Each event counts once, also over a restart.
pub struct ProjectsService {
    pub store: Store,
}

#[async_trait::async_trait]
impl Service for ProjectsService {
    fn name(&self) -> &'static str {
        "projects"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before reading, so that nothing falls in between.
        let mut live = self.store.subscribe();
        let mut seen = self.store.read(projects_store::seen).await.map_err(|error| failed(&error))?;
        seen = self.handle_all(seen).await?;
        // The hub may have stopped after a reaction and before this.
        self.tell_leaders().await?;
        seen = self.handle_all(seen).await?;
        loop {
            let heard = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                heard = live.recv() => heard,
            };
            match heard {
                Err(RecvError::Closed) => return Ok(()),
                Ok(event) if event.seq <= seen => {}
                // Most events end here, without asking the database.
                Ok(event) if event.seq == seen + 1 && !matters(&event) => seen = event.seq,
                Ok(_) | Err(RecvError::Lagged(_)) => seen = self.handle_all(seen).await?,
            }
        }
    }
}

fn failed(error: &huxflux_kernel::Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

impl ProjectsService {
    /// Everything after `seen`, and what follows from it. Returns the last event.
    async fn handle_all(&self, mut seen: u64) -> anyhow::Result<u64> {
        let mut has_reacted = false;
        loop {
            let events = match self.store.events_after(seen, PAGE).await.map_err(|error| failed(&error))? {
                Replay::Events(events) => events,
                Replay::Reset => {
                    seen = self.start_again().await?;
                    has_reacted = true;
                    continue;
                }
            };
            let Some(last) = events.last().map(|event| event.seq) else {
                if !has_reacted {
                    return Ok(seen);
                }
                has_reacted = false;
                self.tell_leaders().await?;
                continue;
            };
            let is_full = events.len() >= PAGE as usize;
            for event in events.into_iter().filter(matters) {
                self.handle(event).await?;
                has_reacted = true;
            }
            seen = last;
            if is_full {
                self.save(seen).await?;
            }
        }
    }

    async fn tell_leaders(&self) -> anyhow::Result<()> {
        self.store.write(tell_leaders).await.map_err(|error| failed(&error))
    }

    /// The work and the event's number are saved together, so it is neither lost nor done twice.
    async fn handle(&self, event: Event) -> anyhow::Result<()> {
        let seq = event.seq;
        let kind = event.kind.clone();
        let handled = self.store.write(move |tx| {
            react(tx, &event)?;
            projects_store::save_seen(tx.connection(), seq)
        });
        if let Err(error) = handled.await {
            // One event that can't be handled must not hold up all projects.
            tracing::error!("a project could not react to {kind}: {error}");
            self.save(seq).await?;
        }
        Ok(())
    }

    async fn save(&self, seen: u64) -> anyhow::Result<()> {
        self.store
            .write(move |tx| projects_store::save_seen(tx.connection(), seen))
            .await
            .map_err(|error| failed(&error))
    }

    async fn start_again(&self) -> anyhow::Result<u64> {
        let caught_up = self.store.write(|tx| {
            let newest = current_seq(tx.connection())?;
            catch_up(tx)?;
            projects_store::save_seen(tx.connection(), newest)?;
            Ok(newest)
        });
        caught_up.await.map_err(|error| failed(&error))
    }
}
