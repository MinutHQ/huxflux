//! Keeps the hub connected to its relay, and opens the other half for each app that arrives.

use std::{convert::Infallible, future::pending, sync::Arc, time::Duration};

use axum::Router;
use futures_util::StreamExt;
use huxflux_kernel::{Error, Result, Retry};
use huxflux_protocol::Event;
use huxflux_store::{NewEvent, Store};
use huxflux_tunnel::{Socket, bytes, dial};
use huxflux_web::Web;
use reqwest::{Client, redirect::Policy};
use tokio::{
    select,
    sync::{
        Semaphore,
        broadcast::{Receiver, error::RecvError},
    },
    task::JoinSet,
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::tungstenite::Message;

use crate::{
    commands::use_relay::RELAY_SET,
    remote_connection::serve_app,
    remote_model::{Relay, Remote, State},
    remote_store,
};

/// The relay asks for a sign of life more often than this.
const SILENCE: Duration = Duration::from_secs(60);
/// The relay has a limit too, but is not trusted to keep it.
const CONNECTIONS: usize = 200;

struct Host {
    web: Web,
    remote: Remote,
    api: Router,
    http: Client,
    room: Arc<Semaphore>,
}

/// Serves `api` to paired apps through the relay that the user chose, until the hub stops.
pub async fn serve(web: Web, remote: Remote, api: Router) {
    let stop = web.stop.clone();
    select! {
        () = stop.cancelled() => {}
        result = follow_choice(web, remote, api) => if let Err(error) = result {
            tracing::error!("access from anywhere ended: {error}");
        },
    }
}

async fn follow_choice(web: Web, remote: Remote, api: Router) -> Result<()> {
    let http = Client::builder().redirect(Policy::none()).build().map_err(Error::internal)?;
    let host = Host { web, remote, api, http, room: Arc::new(Semaphore::new(CONNECTIONS)) };
    let mut events = host.web.store.subscribe();
    let mut relay = host.web.store.read(remote_store::relay).await?;
    loop {
        // Whatever is dropped here ends the connections of all apps.
        relay = select! {
            other = another_choice(&host.web.store, &mut events, relay.as_ref()) => other?,
            never = host.keep_connected(relay.as_ref()) => match never {},
        };
    }
}

/// Returns only when it is a different one, because a busy hub can miss events.
async fn another_choice(
    store: &Store,
    events: &mut Receiver<Arc<Event>>,
    now: Option<&Relay>,
) -> Result<Option<Relay>> {
    loop {
        match events.recv().await {
            Ok(event) if event.kind != RELAY_SET => continue,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            // The hub stops.
            Err(RecvError::Closed) => pending().await,
        }
        let chosen = store.read(remote_store::relay).await?;
        if chosen.as_ref() != now {
            return Ok(chosen);
        }
    }
}

impl Host {
    async fn keep_connected(&self, relay: Option<&Relay>) -> Infallible {
        let Some(relay) = relay else {
            self.tell(State::Off).await;
            loop {
                pending::<()>().await;
            }
        };
        let mut apps = JoinSet::new();
        let mut retry = Retry::default();
        self.tell(State::Connecting { problem: None }).await;
        loop {
            let started = Instant::now();
            let ended = self.listen(relay, &mut apps).await;
            let problem = ended.err().map(|error| error.message().to_owned());
            tracing::debug!(problem, "no connection to the relay");
            self.tell(State::Connecting { problem }).await;
            // Apps that are connected already go on in the meantime.
            sleep(retry.after(started.elapsed())).await;
        }
    }

    async fn listen(&self, relay: &Relay, apps: &mut JoinSet<()>) -> Result<()> {
        let mut socket = dial(&self.http, relay.address(&["hub"])?, Some(&relay.token)).await?;
        self.tell(State::Connected).await;
        while let Some(connection) = next(&mut socket).await {
            // Forgets those that have ended.
            while apps.try_join_next().is_some() {}
            let Ok(room) = Arc::clone(&self.room).try_acquire_owned() else {
                tracing::warn!("too many apps are connected");
                continue;
            };
            let (address, http) = (relay.address(&["accept", &connection])?, self.http.clone());
            let (web, remote, api) = (self.web.clone(), self.remote.clone(), self.api.clone());
            apps.spawn(async move {
                let served =
                    async { serve_app(bytes(dial(&http, address, None).await?), web, remote, api).await };
                if let Err(error) = served.await {
                    tracing::debug!("an app could not connect: {error}");
                }
                drop(room);
            });
        }
        Ok(())
    }

    async fn tell(&self, state: State) {
        if !self.remote.set_state(state.clone()) {
            return;
        }
        let told = self.web.store.write(move |tx| {
            let data = serde_json::to_value(&state)?;
            tx.publish(NewEvent { topic: "remote".into(), kind: "remote.changed", actor: None, data })
        });
        if let Err(error) = told.await {
            tracing::error!("telling apps about the relay failed: {error}");
        }
    }
}

/// The name of the next connection. `None` once the relay is gone.
async fn next(socket: &mut Socket) -> Option<String> {
    loop {
        match timeout(SILENCE, socket.next()).await {
            Ok(Some(Ok(Message::Text(name)))) => return Some(name.to_string()),
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::Supervisor;
    use huxflux_policy::Caller::User;

    use super::*;
    use crate::use_relay;

    #[tokio::test]
    async fn missed_events_cut_nobody_off_unless_the_relay_is_another_one() {
        let folder = tempfile::tempdir().unwrap();
        let migrations = [huxflux_access::MIGRATIONS, crate::MIGRATIONS].concat();
        let (store, service) = Store::open(&folder.path().join("hub.db"), &migrations).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(pending()));
        store.write(|tx| use_relay(tx, User, Some("https://one.example"))).await.unwrap();
        let now = store.read(remote_store::relay).await.unwrap();

        let (sender, mut events) = tokio::sync::broadcast::channel(1);
        let event = |kind: &str| {
            let event =
                serde_json::json!({ "seq": 1, "topic": "remote", "type": kind, "at_ms": 0, "data": {} });
            Arc::new(serde_json::from_value::<Event>(event).unwrap())
        };
        for _ in 0..3 {
            sender.send(event("agent.changed")).unwrap();
        }
        let waiting = another_choice(&store, &mut events, now.as_ref());
        let (chosen, ()) = tokio::join!(waiting, async {
            assert!(store.read(remote_store::relay).await.unwrap() == now);
            store.write(|tx| use_relay(tx, User, None)).await.unwrap();
            sender.send(event(RELAY_SET)).unwrap();
        });
        assert!(chosen.unwrap().is_none(), "it must wait until something else is chosen");
    }
}
