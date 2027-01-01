//! Closes previews when what they belong to goes away.

use std::collections::HashSet;

use huxflux_access::{CLIENT_REMOVED, clients};
use huxflux_kernel::{LocalhostId, PreviewId, Result, Service};
use huxflux_store::{NewEvent, Store};
use huxflux_workspaces::{WorkspaceState, workspace};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::{previews_events::PreviewEvent, previews_localhost_model::OffReason, previews_state::Previews};

pub struct PreviewsService {
    pub store: Store,
    pub previews: Previews,
}

#[async_trait::async_trait]
impl Service for PreviewsService {
    fn name(&self) -> &'static str {
        "previews"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        stop.run_until_cancelled(self.watch()).await;
        Ok(())
    }
}

impl PreviewsService {
    async fn watch(&self) {
        let mut events = self.store.subscribe();
        loop {
            let matters = match events.recv().await {
                Ok(event) => {
                    [CLIENT_REMOVED, "workspace.removing", "workspace.removed"].contains(&event.kind.as_str())
                }
                Err(RecvError::Lagged(_)) => true,
                Err(RecvError::Closed) => return,
            };
            if matters {
                check(&self.store, &self.previews).await;
            }
        }
    }
}

/// Closes what may not be open any more. All of them if that can't be known.
pub(crate) async fn check(store: &Store, previews: &Previews) {
    let needs = previews.needs().into_iter().map(|(id, place, device)| (Used::Preview(id), place, device));
    let localhosts = previews.localhosts().needs().into_iter();
    let needs = needs.chain(localhosts.map(|(id, place, device)| (Used::Localhost(id), place, device)));
    let open: Vec<_> = needs.collect();
    if open.is_empty() {
        return;
    }
    let all: Vec<_> = open.iter().map(|(id, ..)| (*id, OffReason::WorkspaceGone)).collect();
    let read = store.read(move |connection| {
        let known: HashSet<_> = clients(connection)?.iter().map(|client| client.id.to_string()).collect();
        let mut gone = Vec::new();
        for (id, place, device) in open {
            let is_ready = workspace(connection, place)?.is_some_and(|it| it.state == WorkspaceState::Ready);
            if !is_ready {
                gone.push((id, OffReason::WorkspaceGone));
            } else if device.is_some_and(|client| !known.contains(&client)) {
                gone.push((id, OffReason::Closed));
            }
        }
        Ok((gone, known))
    });
    let gone = match read.await {
        Ok((gone, known)) => {
            previews.keep_only(&known);
            gone
        }
        Err(error) => {
            tracing::warn!(%error, "can't check who may use previews, so all are closed");
            all
        }
    };
    let mut gone_previews = Vec::new();
    for (id, reason) in gone {
        match id {
            Used::Preview(id) => gone_previews.push(id),
            Used::Localhost(id) => {
                previews.localhosts().close(id, Some(reason));
            }
        }
    }
    close_all(store, previews, gone_previews).await;
}

#[derive(Clone, Copy)]
enum Used {
    Preview(PreviewId),
    Localhost(LocalhostId),
}

pub(crate) async fn close_all(store: &Store, previews: &Previews, gone: Vec<PreviewId>) {
    for id in gone.into_iter().filter(|id| previews.close(*id)) {
        let told = store.write(move |tx| tx.publish(closed(id, None)?)).await;
        told.unwrap_or_else(|error| tracing::warn!(%error, "can't tell that a preview is closed"));
    }
}

pub(crate) fn closed(id: PreviewId, actor: Option<&str>) -> Result<NewEvent> {
    NewEvent::new(format!("preview:{id}"), actor.map(Into::into), &PreviewEvent::Closed { id })
}
