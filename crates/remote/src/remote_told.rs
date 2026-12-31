//! What a relay hears about this hub, if the user signed in there.

use std::{convert::Infallible, future::pending, sync::Arc};

use futures_util::{SinkExt, stream::SplitSink};
use huxflux_kernel::Result;
use huxflux_protocol::Event;
use huxflux_store::Store;
use huxflux_tunnel::Socket;
use serde_json::json;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio_tungstenite::tungstenite::Message;

use crate::{
    remote_model::{Admitted, Relay},
    remote_sign_in::own_name,
};

/// The name lets the user choose between their hubs. The relay gets only the hashes of the passes.
async fn about(store: &Store, admitted: Admitted, relay: &Relay) -> Result<String> {
    let machines = store.read(admitted.machines).await?;
    let passes: Vec<_> = machines.into_iter().map(|machine| relay.pass(machine).hash()).collect();
    Ok(json!({ "name": own_name(), "version": env!("CARGO_PKG_VERSION"), "passes": passes }).to_string())
}

/// Says it at first, and again when other machines may come.
pub(crate) async fn keep_telling(
    store: &Store,
    admitted: Admitted,
    relay: &Relay,
    sink: &mut SplitSink<Socket, Message>,
) -> Result<Infallible> {
    let mut events = store.subscribe();
    let mut told = String::new();
    loop {
        let now = about(store, admitted, relay).await?;
        if now != told {
            sink.send(Message::text(now.clone())).await?;
            told = now;
        }
        next_change(&mut events, admitted.topic).await;
    }
}

async fn next_change(events: &mut Receiver<Arc<Event>>, topic: &str) {
    loop {
        match events.recv().await {
            Ok(event) if event.topic != topic => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            // The hub stops.
            Err(RecvError::Closed) => pending().await,
        }
    }
}
