//! What a relay hears about this hub.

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
    commands::set_outside::OUTSIDE_SET,
    remote_model::{Admitted, Relay},
    remote_outside_store::is_on,
    remote_sign_in::own_name,
};

/// Only a relay that knows the user hears the name, which lets them choose between their hubs, and which machines may
/// come. The others let everyone through. The relay gets only the hashes of the passes.
async fn about(store: &Store, admitted: Admitted, relay: &Relay) -> Result<String> {
    let outside = store.read(is_on).await?;
    if relay.signed_in.is_none() {
        return Ok(json!({ "outside": outside }).to_string());
    }
    let machines = store.read(admitted.machines).await?;
    let passes: Vec<_> = machines.into_iter().map(|machine| relay.pass(machine).hash()).collect();
    let (name, version) = (own_name(), env!("CARGO_PKG_VERSION"));
    Ok(json!({ "name": name, "version": version, "passes": passes, "outside": outside }).to_string())
}

/// Says it at first, and again when others may come.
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
            Ok(event) if event.topic != topic && event.kind != OUTSIDE_SET => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            // The hub stops.
            Err(RecvError::Closed) => pending().await,
        }
    }
}
