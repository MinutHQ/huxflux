use huxflux_decisions::Deciders;
use huxflux_kernel::{Result, Service};
use huxflux_store::Store;
use huxflux_tasks::{RepositoryChoice, settle_repository, undecided};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::placement_flow::{Asked, Placed, place};

/// Looks for the repository of every task that waits for one.
pub struct PlacementService {
    pub store: Store,
    pub deciders: Deciders,
}

#[async_trait::async_trait]
impl Service for PlacementService {
    fn name(&self) -> &'static str {
        "placement"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before looking, so that nothing falls in between.
        let mut live = self.store.subscribe();
        loop {
            let settled = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                settled = self.settle_all() => settled,
            };
            if let Err(error) = settled {
                tracing::warn!(%error, "could not choose a repository");
            }
            loop {
                let heard = tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    heard = live.recv() => heard,
                };
                match heard {
                    Err(RecvError::Closed) => return Ok(()),
                    Ok(event) if !event.topic.starts_with("task:") => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => break,
                }
            }
        }
    }
}

impl PlacementService {
    async fn settle_all(&self) -> Result<()> {
        let mut decider_answers = true;
        for waiting in self.store.read(undecided).await? {
            let issue = waiting.issue.as_deref().unwrap_or_default();
            let text = format!("{issue} {}\n\n{}", waiting.title, waiting.text).trim().to_owned();
            let is_from_outside = waiting.is_from_outside;
            let asked = Asked { text, project: waiting.project, is_from_outside };
            let Placed { repository, choice } =
                place(&self.store, &self.deciders, asked, decider_answers).await?;
            // The others shouldn't wait for one that is off.
            decider_answers = match &choice {
                Some(RepositoryChoice::Ask { options }) => options.iter().any(|one| one.percent.is_some()),
                _ => decider_answers,
            };
            self.store.write(move |tx| settle_repository(tx, &waiting, repository, choice)).await?;
        }
        Ok(())
    }
}
