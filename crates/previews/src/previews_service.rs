//! Closes previews when what they belong to goes away.

use std::collections::HashSet;

use huxflux_access::{CLIENT_REMOVED, clients};
use huxflux_kernel::{PreviewId, Service};
use huxflux_store::{NewEvent, Store};
use huxflux_workspaces::{WorkspaceState, workspace};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::previews_state::Previews;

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
    let open = previews.workspaces();
    if open.is_empty() {
        return;
    }
    let all: Vec<_> = open.keys().copied().collect();
    let read = store.read(move |connection| {
        let mut gone = Vec::new();
        for (id, place) in open {
            if workspace(connection, place)?.is_none_or(|found| found.state != WorkspaceState::Ready) {
                gone.push(id);
            }
        }
        let known: HashSet<_> = clients(connection)?.iter().map(|client| client.id.to_string()).collect();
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
    for id in gone.into_iter().filter(|id| previews.close(*id)) {
        let told = store.write(move |tx| tx.publish(closed(id, None))).await;
        told.unwrap_or_else(|error| tracing::warn!(%error, "can't tell that a preview is closed"));
    }
}

pub(crate) fn closed(id: PreviewId, actor: Option<&str>) -> NewEvent {
    NewEvent {
        topic: format!("preview:{id}"),
        kind: "preview.closed",
        actor: actor.map(Into::into),
        data: json!({ "id": id }),
    }
}
