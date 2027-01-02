use huxflux_kernel::{Result, Service};
use huxflux_protocol::Event;
use huxflux_store::{Replay, Store, current_seq, events_after};
use rusqlite::Connection;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::{
    projects_reached::notice_reached,
    projects_reactions::{catch_up, matters, react, tell_leaders},
    projects_store,
};

/// Events read from the database at once.
const PAGE: u32 = 500;

/// Events about what is said come often, and change nothing here.
const TEXT: &str = "entry.";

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
        let seen = self.store.read(projects_store::seen).await.map_err(|error| failed(&error))?;
        // The hub may have stopped after a reaction and before the leaders were told.
        let mut now = Position { seen, has_waiting_news: true };
        self.handle_all(&mut now, true).await?;
        loop {
            let heard = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                heard = live.recv() => heard,
            };
            match heard {
                Err(RecvError::Closed) => return Ok(()),
                Ok(event) if event.seq <= now.seen => {}
                // Most events end here, without asking the database.
                Ok(event) if event.seq == now.seen + 1 && !now.counts(&event) => now.seen = event.seq,
                Ok(_) | Err(RecvError::Lagged(_)) => self.handle_all(&mut now, false).await?,
            }
        }
    }
}

struct Position {
    seen: u64,
    /// News waits for something to change. Any event can be that, so none is left out until it was told.
    has_waiting_news: bool,
}

impl Position {
    fn counts(&self, event: &Event) -> bool {
        matters(event) || self.has_waiting_news && !event.kind.starts_with(TEXT)
    }
}

fn failed(error: &huxflux_kernel::Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

/// Whether a project still has to react to something. Finished work, for example, isn't on its way to the
/// project's line before that, so it would look as if nothing was left.
fn is_behind(connection: &Connection, seen: u64) -> Result<bool> {
    Ok(match events_after(connection, seen, PAGE)? {
        Replay::Events(events) => events.len() >= PAGE as usize || events.iter().any(matters),
        Replay::Reset => true,
    })
}

impl ProjectsService {
    /// Everything that happened since, and what follows from it.
    async fn handle_all(&self, now: &mut Position, mut has_reacted: bool) -> anyhow::Result<()> {
        loop {
            let events =
                match self.store.events_after(now.seen, PAGE).await.map_err(|error| failed(&error))? {
                    Replay::Events(events) => events,
                    Replay::Reset => {
                        now.seen = self.start_again().await?;
                        has_reacted = true;
                        continue;
                    }
                };
            let Some(last) = events.last().map(|event| event.seq) else {
                if !has_reacted {
                    return Ok(());
                }
                has_reacted = !self.tell_leaders(now).await?;
                continue;
            };
            let is_full = events.len() >= PAGE as usize;
            for event in events {
                has_reacted |= now.counts(&event);
                if matters(&event) {
                    self.handle(event).await?;
                }
            }
            now.seen = last;
            if is_full {
                self.save(last).await?;
            }
        }
    }

    /// Does nothing and returns `false` if something happened in the meantime. That comes first.
    async fn tell_leaders(&self, now: &mut Position) -> anyhow::Result<bool> {
        let seen = now.seen;
        let told = self.store.write(move |tx| {
            if is_behind(tx.connection(), seen)? {
                return Ok(None);
            }
            let waits = tell_leaders(tx)?;
            notice_reached(tx)?;
            Ok(Some(waits))
        });
        let Some(waits) = told.await.map_err(|error| failed(&error))? else { return Ok(false) };
        now.has_waiting_news = waits;
        Ok(true)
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn as_long_as_news_waits_only_text_is_left_out() {
        let event = |kind: &str| Event {
            seq: 1,
            at_ms: 0,
            topic: "agent:x".into(),
            kind: kind.into(),
            actor: None,
            data: json!({}),
        };
        for (kind, always, while_waiting) in [
            ("approval.answered", true, true),
            ("question.asked", false, true),
            ("machine.removed", false, true),
            ("entry.text", false, false),
        ] {
            let counts = |has_waiting_news| Position { seen: 0, has_waiting_news }.counts(&event(kind));
            assert_eq!((counts(false), counts(true)), (always, while_waiting), "{kind}");
        }
    }
}
