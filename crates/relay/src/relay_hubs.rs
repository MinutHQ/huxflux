//! Which hubs are connected, and which apps wait for one. Nothing of it is saved.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::extract::ws::WebSocket;
use huxflux_kernel::{Error, ErrorKind, Result, Token, hash_secret};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// How long connections get to end when the relay stops.
pub const GRACE: Duration = Duration::from_secs(3);
/// Shorter ones could be guessed. The hub makes longer ones.
const SHORTEST_TOKEN: usize = 32;

#[derive(Clone, Debug)]
pub struct Limits {
    pub hubs: usize,
    /// Of each hub.
    pub connections: usize,
    /// `None` allows every hub.
    pub allowed: Option<BTreeSet<String>>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { hubs: 10_000, connections: 100, allowed: None }
    }
}

#[derive(Clone)]
pub struct Relay(Arc<Inner>);

struct Inner {
    limits: Limits,
    hubs: Mutex<Hubs>,
    waiting: Mutex<HashMap<String, oneshot::Sender<WebSocket>>>,
    stop: CancellationToken,
}

#[derive(Default)]
struct Hubs {
    connected: HashMap<String, Hub>,
    last: u64,
}

struct Hub {
    /// Tells a new connection of the same hub from the earlier one.
    number: u64,
    /// Gets the name of each connection that an app opened.
    news: mpsc::Sender<String>,
    room: Arc<Semaphore>,
    replaced: CancellationToken,
}

/// A connected hub. It is forgotten when this is dropped.
pub(crate) struct Registration {
    relay: Relay,
    address: String,
    number: u64,
    pub(crate) news: mpsc::Receiver<String>,
    /// The hub connected again, or the relay stops.
    pub(crate) ended: CancellationToken,
}

/// An app that waits for its hub to open the other half.
pub(crate) struct Waiting {
    relay: Relay,
    name: String,
    pub(crate) other: oneshot::Receiver<WebSocket>,
    /// Counts it until it ends.
    _room: OwnedSemaphorePermit,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Relay {
    pub fn new(limits: Limits) -> Self {
        let stop = CancellationToken::new();
        Self(Arc::new(Inner { limits, hubs: Mutex::default(), waiting: Mutex::default(), stop }))
    }

    /// Ends all connections. Apps and hubs connect again by themselves.
    pub fn stop(&self) {
        self.0.stop.cancel();
    }

    pub fn stopped(&self) -> CancellationToken {
        self.0.stop.clone()
    }

    /// The hub's address comes from its secret, so nobody else can take its place, and nothing has to be saved.
    pub(crate) fn register(&self, token: &str) -> Result<Registration> {
        if token.len() < SHORTEST_TOKEN {
            return Err(Error::denied("weak_token", "The token is too short."));
        }
        let (address, limits) = (hash_secret(token), &self.0.limits);
        if limits.allowed.as_ref().is_some_and(|allowed| !allowed.contains(&address)) {
            return Err(Error::denied("not_allowed", "This hub may not use this relay."));
        }
        let mut hubs = lock(&self.0.hubs);
        if hubs.connected.len() >= limits.hubs && !hubs.connected.contains_key(&address) {
            return Err(Error::new(ErrorKind::Limited, "relay_full", "This relay is full."));
        }
        hubs.last += 1;
        let (number, ended) = (hubs.last, self.0.stop.child_token());
        let (sender, news) = mpsc::channel(limits.connections.max(1));
        let earlier = hubs.connected.remove(&address);
        // Connections that go on still count.
        let room = earlier.as_ref().map(|hub| Arc::clone(&hub.room));
        let room = room.unwrap_or_else(|| Arc::new(Semaphore::new(limits.connections)));
        if let Some(earlier) = earlier {
            earlier.replaced.cancel();
        }
        hubs.connected.insert(address.clone(), Hub { number, news: sender, room, replaced: ended.clone() });
        Ok(Registration { relay: self.clone(), address, number, news, ended })
    }

    /// Asks the hub to open the other half of a connection.
    pub(crate) fn wait_for(&self, address: &str) -> Result<Waiting> {
        let offline = || Error::not_found("hub_offline", "This hub is not connected.");
        let full =
            || Error::new(ErrorKind::Limited, "too_many_connections", "This hub has no room for more.");
        let hubs = lock(&self.0.hubs);
        let hub = hubs.connected.get(address).ok_or_else(offline)?;
        let room = Arc::clone(&hub.room).try_acquire_owned().map_err(|_| full())?;
        // Whoever knows the name can take the hub's place, so it can't be guessed.
        let name = Token::generate("connection")?.reveal().to_owned();
        let (sender, other) = oneshot::channel();
        lock(&self.0.waiting).insert(name.clone(), sender);
        let waiting = Waiting { relay: self.clone(), name: name.clone(), other, _room: room };
        hub.news.try_send(name).map_err(|_| full())?;
        Ok(waiting)
    }

    /// Each name works once.
    pub(crate) fn take(&self, name: &str) -> Result<oneshot::Sender<WebSocket>> {
        let gone = || Error::not_found("connection_gone", "Nobody waits for this connection any more.");
        lock(&self.0.waiting).remove(name).ok_or_else(gone)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut hubs = lock(&self.relay.0.hubs);
        if hubs.connected.get(&self.address).is_some_and(|hub| hub.number == self.number) {
            hubs.connected.remove(&self.address);
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        lock(&self.relay.0.waiting).remove(&self.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "a token that is long enough to be one";

    fn relay(connections: usize) -> Relay {
        Relay::new(Limits { hubs: 1, connections, allowed: None })
    }

    #[test]
    fn a_hub_that_connects_again_replaces_itself_and_only_itself() {
        let relay = relay(1);
        let address = hash_secret(TOKEN);
        let mut first = relay.register(TOKEN).unwrap();
        let waiting = relay.wait_for(&address).unwrap();
        assert!(first.news.try_recv().is_ok());
        let mut second = relay.register(TOKEN).unwrap();
        assert!(first.ended.is_cancelled() && !second.ended.is_cancelled());
        drop(first);
        assert_eq!(relay.wait_for(&address).err().unwrap().code(), "too_many_connections");
        drop(waiting);
        let _waiting = relay.wait_for(&address).unwrap();
        assert!(second.news.try_recv().is_ok());
        let other = relay.register("another token that is long enough");
        assert_eq!(other.err().unwrap().code(), "relay_full");
        drop(second);
        assert_eq!(relay.wait_for(&address).err().unwrap().code(), "hub_offline");
    }

    #[test]
    fn a_connection_can_be_taken_once_and_only_while_the_app_waits() {
        let relay = relay(10);
        let mut hub = relay.register(TOKEN).unwrap();
        let waiting = relay.wait_for(&hub.address).unwrap();
        let name = hub.news.try_recv().unwrap();
        assert!(relay.take(&name).is_ok() && relay.take(&name).is_err());
        drop(waiting);
        drop(relay.wait_for(&hub.address).unwrap());
        assert!(relay.take(&hub.news.try_recv().unwrap()).is_err());
        assert!(lock(&relay.0.waiting).is_empty());
    }

    #[test]
    fn a_relay_can_be_for_some_hubs_only() {
        let allowed = Some(BTreeSet::from([hash_secret(TOKEN)]));
        let relay = Relay::new(Limits { allowed, ..Limits::default() });
        assert!(relay.register(TOKEN).is_ok());
        let other = relay.register("another token that is long enough");
        assert_eq!(other.err().unwrap().code(), "not_allowed");
        assert_eq!(relay.register("short").err().unwrap().code(), "weak_token");
    }
}
