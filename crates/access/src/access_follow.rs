use huxflux_kernel::{ArtifactKeyId, Result};
use huxflux_store::Store;
use rusqlite::Connection;
use tokio::sync::broadcast::error::RecvError;

use crate::{
    access_artifact_keys_store::find,
    access_queries::clients,
    commands::{remove_artifact_key::ARTIFACT_KEY_REMOVED, remove_client::CLIENT_REMOVED},
};

/// Returns when this client may no longer use the hub, for answers that stay open. Also if that can't be known.
pub async fn until_removed(store: &Store, client: String) {
    let topic = format!("client:{client}");
    let is_there = move |connection: &Connection| {
        Ok(clients(connection)?.iter().any(|known| known.id.to_string() == client))
    };
    until_gone(store, &topic, CLIENT_REMOVED, is_there).await;
}

/// The same for the key of another system.
pub async fn until_key_removed(store: &Store, id: ArtifactKeyId) {
    let is_there = move |connection: &Connection| Ok(find(connection, id)?.is_some());
    until_gone(store, &format!("artifact-key:{id}"), ARTIFACT_KEY_REMOVED, is_there).await;
}

async fn until_gone(
    store: &Store,
    topic: &str,
    kind: &str,
    is_there: impl Fn(&Connection) -> Result<bool> + Clone + Send + 'static,
) {
    // Before reading, so that nothing falls in between.
    let mut events = store.subscribe();
    loop {
        if !matches!(store.read(is_there.clone()).await, Ok(true)) {
            return;
        }
        loop {
            match events.recv().await {
                Ok(event) if event.kind == kind && event.topic == topic => return,
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return,
            }
        }
    }
}
