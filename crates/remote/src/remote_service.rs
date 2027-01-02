//! Keeps the hub connected to its relay, and opens the other half for each app that arrives.

use std::{convert::Infallible, future::pending, sync::Arc, time::Duration};

use axum::Router;
use futures_util::{SinkExt, StreamExt, stream::SplitStream};
use huxflux_kernel::{Error, ErrorKind, Result, Retry};
use huxflux_protocol::Event;
use huxflux_store::{NewEvent, Store};
use huxflux_tunnel::{Session, Socket, bytes, dial, dial_as_hub};
use huxflux_web::Web;
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use tokio::{
    join, select,
    sync::{
        Semaphore,
        broadcast::{Receiver, error::RecvError},
    },
    task::JoinSet,
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use crate::{
    commands::use_relay::RELAY_SET,
    remote_connection::serve_app,
    remote_ended::{end_all, keep_ending},
    remote_events::RemoteEvent,
    remote_model::{Admitted, LastWords, Relay, Remote, State},
    remote_outside_model::WebAddress,
    remote_outside_service::Certificates,
    remote_store,
    remote_strangers::serve_outside,
    remote_told::{NO_LAST_WORDS, keep_telling},
};

/// The relay asks for a sign of life more often than this.
const SILENCE: Duration = Duration::from_secs(60);
/// The relay has a limit too, but is not trusted to keep it.
const CONNECTIONS: usize = 200;
/// Of strangers at the web address. They can't take the room of apps.
const STRANGERS: usize = 100;
/// The hub has to stop soon, even if the relay doesn't answer.
const AT_STOP: Duration = Duration::from_secs(2);
/// For the last thing that the hub says to a relay that the user no longer wants.
const GOODBYE: Duration = Duration::from_secs(2);

struct Host {
    web: Web,
    remote: Remote,
    api: Router,
    admitted: Admitted,
    last_words: Arc<dyn LastWords>,
    http: Client,
    room: Arc<Semaphore>,
    room_for_strangers: Arc<Semaphore>,
}

/// What the relay says.
#[derive(Debug, PartialEq, Eq)]
enum News {
    /// The name of a connection that an app or a machine opened.
    App(String),
    /// The same for a stranger at the web address.
    Stranger(String),
    /// Where strangers come, if the hub asked for that.
    Address(Option<WebAddress>),
    /// The user's devices may have got the last words with this mark.
    Told(String),
}

impl News {
    /// `None` for what a later relay may say.
    fn read(text: &str) -> Option<Self> {
        if !text.starts_with('{') {
            return Some(Self::App(text.to_owned()));
        }
        let said: Value = serde_json::from_str(text).ok()?;
        if let Some(name) = said.get("outside") {
            return Some(Self::Stranger(name.as_str()?.to_owned()));
        }
        if let Some(mark) = said.get("told") {
            return Some(Self::Told(mark.as_str()?.to_owned()));
        }
        Some(Self::Address(said.get("address")?.as_str().and_then(WebAddress::read)))
    }
}

/// Serves `api` to paired apps and `admitted` machines through the relay that the user chose, until the hub stops.
pub async fn serve(
    web: Web,
    remote: Remote,
    api: Router,
    admitted: Admitted,
    last_words: Arc<dyn LastWords>,
) {
    if let Err(error) = serve_until_stopped(web, remote, api, (admitted, last_words)).await {
        tracing::error!("access from anywhere ended: {error}");
    }
}

async fn serve_until_stopped(
    web: Web,
    remote: Remote,
    api: Router,
    (admitted, last_words): (Admitted, Arc<dyn LastWords>),
) -> Result<()> {
    let (stop, store, http) = (web.stop.clone(), web.store.clone(), http()?);
    let more = Arc::clone(&remote.sign_in_ended);
    let room = Arc::new(Semaphore::new(CONNECTIONS));
    let room_for_strangers = Arc::new(Semaphore::new(STRANGERS));
    let host = Host { web, remote, api, admitted, last_words, http: http.clone(), room, room_for_strangers };
    select! {
        () = stop.cancelled() => {}
        never = follow_choice(host) => match never? {},
        never = keep_ending(&store, &http, &more) => match never? {},
    }
    // The user may have chosen something else just now. What doesn't end here does after the next start.
    timeout(AT_STOP, end_all(&store, &http)).await.map_or(Ok(()), |left| left.map(drop))
}

pub(crate) fn http() -> Result<Client> {
    Client::builder().redirect(Policy::none()).build().map_err(Error::internal)
}

async fn follow_choice(host: Host) -> Result<Infallible> {
    let mut events = host.web.store.subscribe();
    let mut relay = host.web.store.read(remote_store::relay).await?;
    loop {
        let leaving = CancellationToken::new();
        // What is dropped with it ends the connections of all apps.
        let connected = host.keep_connected(relay.as_ref(), &leaving);
        let next = async {
            let next = another_choice(&host.web.store, &mut events, relay.as_ref()).await;
            leaving.cancel();
            next
        };
        let (next, ()) = join!(next, async {
            let gone = async {
                leaving.cancelled().await;
                sleep(GOODBYE).await;
            };
            select! { () = connected => {}, () = gone => {} }
        });
        let next = next?;
        host.remote.sign_in_ended.notify_one();
        relay = next;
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
    fn session(&self, relay: &Relay) -> Option<Session> {
        let refresh = relay.signed_in.as_ref()?.refresh.clone();
        Some(Session::new(self.http.clone(), relay.url.clone(), refresh))
    }

    /// Until the user has chosen something else.
    async fn keep_connected(&self, relay: Option<&Relay>, leaving: &CancellationToken) {
        self.remote.doorway.forget();
        let Some(relay) = relay else {
            self.tell(None, State::Off).await;
            return leaving.cancelled().await;
        };
        let mut apps = JoinSet::new();
        let mut retry = Retry::default();
        let session = self.session(relay);
        self.tell(Some(relay), State::Connecting { problem: None }).await;
        loop {
            let started = Instant::now();
            let ended = self.listen(relay, session.as_ref(), &mut apps, leaving).await;
            if leaving.is_cancelled() {
                return;
            }
            // Apps that are connected already go on in the meantime.
            let wait = match ended {
                Err(error) if error.kind() == ErrorKind::Unauthenticated => {
                    self.tell(Some(relay), State::SignedOut).await;
                    retry.much_later()
                }
                ended => {
                    let problem = ended.err().map(|error| error.message().to_owned());
                    tracing::debug!(problem, "no connection to the relay");
                    self.tell(Some(relay), State::Connecting { problem }).await;
                    retry.after(started.elapsed())
                }
            };
            select! { () = sleep(wait) => {}, () = leaving.cancelled() => return }
        }
    }

    async fn listen(
        &self,
        relay: &Relay,
        session: Option<&Session>,
        apps: &mut JoinSet<()>,
        leaving: &CancellationToken,
    ) -> Result<()> {
        let (mut sink, mut stream) = self.connect(relay, session).await?.split();
        self.tell(Some(relay), State::Connected).await;
        let doorway = &self.remote.doorway;
        let certificates = Certificates { store: &self.web.store, http: &self.http, doorway };
        select! {
            never = keep_telling(&self.web.store, (self.admitted, &*self.last_words), relay, &mut sink) => match never? {},
            never = certificates.keep() => match never? {},
            () = self.answer(relay, &mut stream, apps) => Ok(()),
            // Otherwise this relay would soon tell the user's devices that the hub is away.
            () = leaving.cancelled() => Ok(sink.send(Message::text(NO_LAST_WORDS)).await?),
        }
    }

    async fn answer(&self, relay: &Relay, stream: &mut SplitStream<Socket>, apps: &mut JoinSet<()>) {
        while let Some(news) = next(stream).await {
            // Forgets those that have ended.
            while apps.try_join_next().is_some() {}
            let (connection, is_stranger) = match News::read(&news) {
                Some(News::App(connection)) => (connection, false),
                Some(News::Stranger(connection)) => (connection, true),
                Some(News::Address(address)) => {
                    self.remote.doorway.set_address(address);
                    continue;
                }
                Some(News::Told(mark)) => {
                    let last_words = Arc::clone(&self.last_words);
                    apps.spawn(async move {
                        if let Err(error) = last_words.told(&mark).await {
                            tracing::warn!("devices still show that the hub is away: {error}");
                        }
                    });
                    continue;
                }
                None => continue,
            };
            let room = if is_stranger { &self.room_for_strangers } else { &self.room };
            let Ok(room) = Arc::clone(room).try_acquire_owned() else {
                tracing::warn!(is_stranger, "too many are connected");
                continue;
            };
            let Ok(address) = relay.address(&["accept", &connection]) else { return };
            let http = self.http.clone();
            let (web, remote, api) = (self.web.clone(), self.remote.clone(), self.api.clone());
            apps.spawn(async move {
                let served = async {
                    let io = bytes(dial(&http, address, None).await?);
                    if is_stranger {
                        serve_outside(io, web, &remote.doorway, api).await
                    } else {
                        serve_app(io, web, remote, api).await
                    }
                };
                if let Err(error) = served.await {
                    tracing::debug!(is_stranger, "a connection failed: {error}");
                }
                drop(room);
            });
        }
    }

    async fn connect(&self, relay: &Relay, session: Option<&Session>) -> Result<Socket> {
        let address = relay.address(&["hub"])?;
        let Some(session) = session else {
            return dial_as_hub(&self.http, address, &relay.token, None).await;
        };
        let access = session.access().await?;
        match dial_as_hub(&self.http, address.clone(), &relay.token, Some(&access)).await {
            Err(error) if error.kind() == ErrorKind::Unauthenticated => {
                let access = session.renew(&access).await?;
                dial_as_hub(&self.http, address, &relay.token, Some(&access)).await
            }
            socket => socket,
        }
    }

    async fn tell(&self, relay: Option<&Relay>, state: State) {
        if !self.remote.set_state(relay.map(Relay::hub), state.clone()) {
            return;
        }
        let relay = relay.cloned();
        let told = self.web.store.write(move |tx| {
            if let Some(relay) = &relay
                && matches!(state, State::SignedOut | State::Connected)
            {
                remote_store::set_signed_out(tx.connection(), relay, state == State::SignedOut)?;
            }
            tx.publish(NewEvent::new("remote", None, &RemoteEvent::Changed(state))?)
        });
        if let Err(error) = told.await {
            tracing::error!("telling apps about the relay failed: {error}");
        }
    }
}

/// The name of the next connection. `None` once the relay is gone.
async fn next(stream: &mut SplitStream<Socket>) -> Option<String> {
    loop {
        match timeout(SILENCE, stream.next()).await {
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

    #[test]
    fn what_the_relay_says_is_told_apart() {
        assert_eq!(News::read("connection_1"), Some(News::App("connection_1".into())));
        assert_eq!(News::read(r#"{"outside":"connection_1"}"#), Some(News::Stranger("connection_1".into())));
        let address = WebAddress { name: "a.example".into(), authority: "a.example".into() };
        assert_eq!(News::read(r#"{"address":"https://a.example"}"#), Some(News::Address(Some(address))));
        for none in [r#"{"address":null}"#, r#"{"address":"http://a.example"}"#] {
            assert_eq!(News::read(none), Some(News::Address(None)));
        }
        assert_eq!(News::read(r#"{"told":"ntf_1"}"#), Some(News::Told("ntf_1".into())));
        for unknown in ["{", r#"{"outside":1}"#, r#"{"later":"x"}"#] {
            assert_eq!(News::read(unknown), None, "{unknown}");
        }
    }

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
