//! What a relay hears about this hub.

use std::{convert::Infallible, future::pending, sync::Arc};

use futures_util::{SinkExt, stream::SplitSink};
use huxflux_kernel::Result;
use huxflux_protocol::Event;
use huxflux_store::Store;
use huxflux_tunnel::Socket;
use serde_json::{Value, json};
use tokio::{
    select,
    sync::broadcast::{Receiver, error::RecvError},
    time::{Duration, Instant, sleep_until},
};
use tokio_tungstenite::tungstenite::Message;

use crate::{
    commands::set_outside::OUTSIDE_SET,
    remote_model::{Admitted, LastWords, Relay},
    remote_outside_store::is_on,
    remote_sign_in::own_name,
};

/// The signature in the words works for half a day. The hub can go away at any moment.
const RENEWED: Duration = Duration::from_hours(1);

/// What the relay had is forgotten.
pub(crate) const NO_LAST_WORDS: &str = r#"{"last_words":null}"#;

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

/// Says it at first, and again when others may come or the user's devices would hear something else.
pub(crate) async fn keep_telling(
    store: &Store,
    (admitted, last_words): (Admitted, &dyn LastWords),
    relay: &Relay,
    sink: &mut SplitSink<Socket, Message>,
) -> Result<Infallible> {
    let mut events = store.subscribe();
    let (mut told, mut left) = (String::new(), None);
    let mut change = Change { about: true, words: true };
    let mut fresh_until = Instant::now();
    loop {
        if change.about {
            let now = about(store, admitted, relay).await?;
            if now != told {
                sink.send(Message::text(now.clone())).await?;
                told = now;
            }
        }
        if change.words {
            let now = last_words.current().await?;
            // Also if there are none, because the relay can still have older ones.
            if !now.is_null() || left != Some(Value::Null) {
                sink.send(Message::text(json!({ "last_words": now }).to_string())).await?;
                left = Some(now);
            }
            fresh_until = Instant::now() + RENEWED;
        }
        change = next_change(&mut events, admitted.topic, last_words, fresh_until).await;
    }
}

/// What may be different now.
struct Change {
    about: bool,
    words: bool,
}

async fn next_change(
    events: &mut Receiver<Arc<Event>>,
    topic: &str,
    last_words: &dyn LastWords,
    fresh_until: Instant,
) -> Change {
    loop {
        let event = select! {
            event = events.recv() => event,
            () = sleep_until(fresh_until) => return Change { about: false, words: true },
        };
        match event {
            Ok(event) => {
                let about = event.topic == topic || event.kind == OUTSIDE_SET;
                let words = last_words.depend_on(&event.topic);
                if about || words {
                    return Change { about, words };
                }
            }
            Err(RecvError::Lagged(_)) => return Change { about: true, words: true },
            // The hub stops.
            Err(RecvError::Closed) => pending().await,
        }
    }
}
