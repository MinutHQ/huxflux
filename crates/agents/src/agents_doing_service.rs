//! Tells clients what agents do now. Agents do many small things, so each one is told about only now and then.

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Result, Service};
use huxflux_protocol::{Event, ItemKind};
use huxflux_store::{NewEvent, Store, Tx};
use tokio::{
    sync::{
        broadcast::{Receiver, error::RecvError},
        watch,
    },
    time::sleep,
};
use tokio_util::sync::CancellationToken;

use crate::{agents_doing_store, agents_events::AgentEvent};

/// Harnesses often say what a tool does just after they say that they use it.
const SETTLES: Duration = Duration::from_millis(200);
/// From one time to the next.
const APART: Duration = Duration::from_secs(3);

pub struct DoingService {
    pub store: Store,
    /// Waits as long as this is false.
    pub is_on: watch::Receiver<bool>,
}

impl DoingService {
    pub async fn step(&self) -> Result<()> {
        if self.store.read(agents_doing_store::has_news).await? {
            self.store.write(tell).await?;
        }
        Ok(())
    }

    async fn follow(mut self) {
        // Without a sender, it stays as it is.
        if self.is_on.wait_for(|is_on| *is_on).await.is_err() {
            return std::future::pending().await;
        }
        let mut events = self.store.subscribe();
        loop {
            sleep(SETTLES).await;
            if let Err(error) = self.step().await {
                tracing::error!("telling what agents do failed: {error}");
            }
            sleep(APART).await;
            // What happened meanwhile is still there.
            if !tool_used(&mut events).await {
                return std::future::pending().await;
            }
        }
    }
}

fn tell(tx: &mut Tx<'_>) -> Result<()> {
    for (agent, doing) in agents_doing_store::take_news(tx.connection())? {
        tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::DoingChanged { doing })?)?;
    }
    Ok(())
}

/// False if nothing more will happen.
async fn tool_used(events: &mut Receiver<Arc<Event>>) -> bool {
    loop {
        match events.recv().await {
            Ok(event) if !is_about_tool(&event) => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return true,
            Err(RecvError::Closed) => return false,
        }
    }
}

fn is_about_tool(event: &Event) -> bool {
    ["entry.added", "entry.changed"].contains(&event.kind.as_str())
        && event.data.get("kind").is_some_and(|kind| kind == ItemKind::ToolCall.as_str())
}

#[async_trait::async_trait]
impl Service for DoingService {
    fn name(&self) -> &'static str {
        "what agents do"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        tokio::select! {
            () = stop.cancelled() => {}
            () = self.follow() => {}
        }
        Ok(())
    }
}
