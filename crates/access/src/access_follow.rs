use huxflux_store::Store;
use tokio::sync::broadcast::error::RecvError;

use crate::{access_queries::clients, commands::remove_client::CLIENT_REMOVED};

/// Returns when this client may no longer use the hub, for answers that stay open. Also if that can't be known.
pub async fn until_removed(store: &Store, client: String) {
    // Before reading, so that nothing falls in between.
    let mut events = store.subscribe();
    let topic = format!("client:{client}");
    loop {
        let client = client.clone();
        let read = store.read(move |connection| {
            Ok(clients(connection)?.iter().any(|known| known.id.to_string() == client))
        });
        if !matches!(read.await, Ok(true)) {
            return;
        }
        loop {
            match events.recv().await {
                Ok(event) if event.kind == CLIENT_REMOVED && event.topic == topic => return,
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return,
            }
        }
    }
}
