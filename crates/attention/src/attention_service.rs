//! Tells clients when the list changes. The list itself is worked out again each time.

use std::sync::Arc;

use huxflux_kernel::{Result, Service};
use huxflux_protocol::Event;
use huxflux_store::{NewEvent, Store, Tx};
use tokio::sync::broadcast::{
    Receiver,
    error::{RecvError, TryRecvError},
};
use tokio_util::sync::CancellationToken;

use crate::{
    attention_events::AttentionEvent,
    attention_model::{Need, change},
    attention_queries::{needs, remember},
};

pub const CHANGED: &str = "needs_you.changed";
/// What an agent writes. There is a lot of it, and it never changes what waits for the user.
const TEXT: &str = "entry.";
/// The same, in a few words.
const DOING: &str = "agent.doing_changed";

/// Waits for events after which something else may wait for the user.
#[derive(Debug)]
pub struct Changes(Receiver<Arc<Event>>);

impl Changes {
    pub fn follow(store: &Store) -> Self {
        Self(store.subscribe())
    }

    /// Returns once for everything that has already happened. `None` when the hub stops.
    pub async fn next(&mut self) -> Option<()> {
        loop {
            match self.0.recv().await {
                Ok(event) if !matters(&event) => {}
                Ok(_) | Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return None,
            }
        }
        while !matches!(self.0.try_recv(), Err(TryRecvError::Empty | TryRecvError::Closed)) {}
        Some(())
    }
}

fn matters(event: &Event) -> bool {
    !event.kind.starts_with(TEXT) && ![CHANGED, DOING].contains(&event.kind.as_str())
}

pub struct AttentionService {
    pub store: Store,
}

#[async_trait::async_trait]
impl Service for AttentionService {
    fn name(&self) -> &'static str {
        "attention"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut changes = Changes::follow(&self.store);
        let mut before = None;
        loop {
            match self.compare(before.as_deref()).await {
                Ok(now) => before = Some(now),
                // The next event tries again, and a read of the list is right in any case.
                Err(error) => tracing::error!("finding what waits for the user failed: {error}"),
            }
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                next = changes.next() => if next.is_none() {
                    stop.cancelled().await;
                    return Ok(());
                },
            }
        }
    }
}

impl AttentionService {
    async fn compare(&self, before: Option<&[Need]>) -> Result<Vec<Need>> {
        let now = self.store.read(needs).await?;
        if let Some(change) = change(before, &now) {
            let event = NewEvent::new(
                "needs-you",
                None,
                &AttentionEvent::Changed {
                    added: change.added,
                    removed: change.removed,
                    count: change.count,
                },
            )?;
            let found = now.clone();
            let save = move |tx: &mut Tx<'_>| {
                remember(tx.connection(), &found)?;
                tx.publish(event)
            };
            self.store.write(save).await?;
        }
        Ok(now)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn what_an_agent_writes_and_own_events_are_ignored() {
        for (topic, kind, expected) in [
            ("agent:agt_1", "question.asked", true),
            ("agent:agt_1", "entry.text", false),
            ("agent:agt_1", DOING, false),
            ("needs-you", CHANGED, false),
            ("code-host:github.com", "code_host.changed", true),
        ] {
            let (topic, kind) = (topic.into(), kind.into());
            let event = Event { seq: 1, at_ms: 0, topic, kind, actor: None, data: Value::Null };
            assert_eq!(matters(&event), expected, "{} {}", event.topic, event.kind);
        }
    }
}
