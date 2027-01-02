use std::time::Duration;

use huxflux_kernel::{ArtifactId, Result, Service};
use huxflux_protocol::Event;
use tokio::{
    sync::broadcast::error::RecvError,
    time::{MissedTickBehavior, interval},
};
use tokio_util::sync::CancellationToken;

use crate::editing_desk::Editing;

/// How often it looks for what is due.
const PACE: Duration = Duration::from_secs(5);

/// Saves what people edited, and lets them know what happens with the artifact elsewhere.
pub struct EditingService(pub Editing);

#[async_trait::async_trait]
impl Service for EditingService {
    fn name(&self) -> &'static str {
        "editing"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let editing = self.0;
        let mut events = editing.subscribe();
        let mut ticks = interval(PACE);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        report(editing.restart_all().await);
        loop {
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                _ = ticks.tick() => report(editing.tend().await),
                event = events.recv() => match event {
                    Ok(event) => report(editing.hear(&event).await),
                    Err(RecvError::Lagged(_)) => report(editing.look_again().await),
                    Err(RecvError::Closed) => return Ok(()),
                },
            }
        }
    }
}

/// The next time can go better, so this must not end the hub.
fn report(result: Result<()>) {
    if let Err(error) = result {
        tracing::error!("editing: {error}");
    }
}

impl Editing {
    /// What an event about artifacts or keys means for those who edit.
    pub async fn hear(&self, event: &Event) -> Result<()> {
        if event.topic.starts_with("artifact-key:") {
            return self.check_all().await;
        }
        let Some(Ok(artifact)) = event.topic.strip_prefix("artifact:").map(str::parse::<ArtifactId>) else {
            return Ok(());
        };
        match event.kind.as_str() {
            "artifact.versioned" => match self.take_version(artifact).await {
                Err(error) => {
                    // Such as one that is too large.
                    tracing::warn!(%artifact, "a new version can't be edited: {error}");
                    self.end_all(artifact, &error);
                    Ok(())
                }
                taken => taken,
            },
            "artifact.version_deleted" => self.restart(artifact).await,
            "artifact.removed" => self.close(artifact).await,
            "artifact.access_changed" => self.check_access(artifact).await,
            _ => Ok(()),
        }
    }

    /// Something was missed.
    async fn look_again(&self) -> Result<()> {
        self.check_all().await?;
        self.restart_all().await
    }
}
