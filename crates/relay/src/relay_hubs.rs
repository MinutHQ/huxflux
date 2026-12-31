//! Which hubs are connected, and which apps wait for one. Nothing of it is saved.
//! With sign-in, each hub belongs to the person who signed it in.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use axum::extract::ws::WebSocket;
use huxflux_kernel::{Error, ErrorKind, Result, Token, hash_secret};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{
    relay_passes::{About, Passes, Said},
    relay_sign_in::SignIn,
    relay_store::Session,
};

/// How long connections get to end when the relay stops.
pub const GRACE: Duration = Duration::from_secs(3);
/// Shorter ones could be guessed. The hub makes longer ones.
const SHORTEST_TOKEN: usize = 32;

#[derive(Clone, Debug)]
pub struct Limits {
    pub hubs: usize,
    /// Of each hub.
    pub connections: usize,
    /// Of each person who signed in.
    pub hubs_each: usize,
    /// `None` allows every hub.
    pub allowed: Option<BTreeSet<String>>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { hubs: 10_000, connections: 100, hubs_each: 50, allowed: None }
    }
}

#[derive(Clone)]
pub struct Relay(Arc<Inner>);

struct Inner {
    limits: Limits,
    /// Without it, nobody has to sign in.
    sign_in: Option<SignIn>,
    open: Mutex<HashMap<i64, Weak<Open>>>,
    hubs: Mutex<Hubs>,
    waiting: Mutex<HashMap<String, oneshot::Sender<WebSocket>>>,
    stop: CancellationToken,
}

#[derive(Default)]
struct Hubs {
    connected: HashMap<String, Hub>,
    /// The addresses of each person's hubs.
    owned: HashMap<String, BTreeSet<String>>,
    last: u64,
}

/// A session with at least one connection. They all end with it.
struct Open {
    ended: CancellationToken,
}

/// Someone who signed in, for as long as their connection is open.
#[derive(Clone)]
pub(crate) struct Guest {
    owner: String,
    open: Arc<Open>,
}

impl Guest {
    pub(crate) fn ended(&self) -> CancellationToken {
        self.open.ended.clone()
    }
}

struct Hub {
    guest: Option<Guest>,
    about: About,
    passes: Passes,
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
    pub(crate) guest: Option<Guest>,
}

/// An app that waits for its hub to open the other half.
pub(crate) struct Waiting {
    relay: Relay,
    name: String,
    pub(crate) other: oneshot::Receiver<WebSocket>,
    /// Also ends the connection when the hub is signed out.
    pub(crate) hub: Option<Guest>,
    /// Counts it until it ends.
    _room: OwnedSemaphorePermit,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Relay {
    /// For anyone, or for the hubs in `limits`.
    pub fn new(limits: Limits) -> Self {
        Self::build(limits, None)
    }

    pub fn with_sign_in(limits: Limits, sign_in: SignIn) -> Self {
        Self::build(limits, Some(sign_in))
    }

    fn build(limits: Limits, sign_in: Option<SignIn>) -> Self {
        let (hubs, waiting, open) = (Mutex::default(), Mutex::default(), Mutex::default());
        Self(Arc::new(Inner { limits, sign_in, open, hubs, waiting, stop: CancellationToken::new() }))
    }

    pub(crate) fn sign_in(&self) -> Option<&SignIn> {
        self.0.sign_in.as_ref()
    }

    /// `None` if this relay asks nobody who they are.
    pub(crate) async fn guest(&self, access: &str) -> Result<Option<Guest>> {
        let Some(sign_in) = &self.0.sign_in else { return Ok(None) };
        let missing =
            || Error::new(ErrorKind::Unauthenticated, "sign_in_required", "Sign in to this relay first.");
        let guest = self.open_session(sign_in.session(access).await?.ok_or_else(missing)?);
        // It could have ended before it was in the list.
        sign_in.session(access).await?.ok_or_else(missing)?;
        Ok(Some(guest))
    }

    fn open_session(&self, session: Session) -> Guest {
        let mut sessions = lock(&self.0.open);
        let open = sessions.get(&session.id).and_then(Weak::upgrade).unwrap_or_else(|| {
            let open = Arc::new(Open { ended: CancellationToken::new() });
            sessions.insert(session.id, Arc::downgrade(&open));
            open
        });
        Guest { owner: session.person.owner, open }
    }

    pub(crate) fn end_session(&self, id: i64) {
        if let Some(open) = lock(&self.0.open).remove(&id).and_then(|open| open.upgrade()) {
            open.ended.cancel();
        }
    }

    /// Ends the connections of whoever was signed out by another program, and forgets what is too old.
    pub async fn tidy(&self) -> Result<()> {
        let Some(sign_in) = &self.0.sign_in else { return Ok(()) };
        let open: Vec<i64> = {
            let mut sessions = lock(&self.0.open);
            sessions.retain(|_, open| open.strong_count() > 0);
            sessions.keys().copied().collect()
        };
        let kept: BTreeSet<i64> = sign_in.tidy(open.clone()).await?.into_iter().collect();
        open.into_iter().filter(|id| !kept.contains(id)).for_each(|id| self.end_session(id));
        Ok(())
    }

    /// The connected hubs of this person, by address.
    pub(crate) fn hubs_of(&self, guest: &Guest) -> Vec<(String, About)> {
        let hubs = lock(&self.0.hubs);
        let owned = hubs.owned.get(&guest.owner).into_iter().flatten();
        owned.filter_map(|at| Some((at.clone(), hubs.connected.get(at)?.about.clone()))).collect()
    }

    /// Ends all connections. Apps and hubs connect again by themselves.
    pub fn stop(&self) {
        self.0.stop.cancel();
    }

    pub fn stopped(&self) -> CancellationToken {
        self.0.stop.clone()
    }

    /// The hub's address comes from its secret, so nobody else can take its place, and nothing has to be saved.
    pub(crate) fn register(&self, token: &str, guest: Option<Guest>) -> Result<Registration> {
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
        let owner = guest.as_ref().map(|guest| guest.owner.clone());
        let own = owner.as_ref().and_then(|owner| hubs.owned.get(owner));
        if own.is_some_and(|own| own.len() >= limits.hubs_each && !own.contains(&address)) {
            return Err(Error::new(ErrorKind::Limited, "too_many_hubs", "You have too many hubs here."));
        }
        hubs.last += 1;
        let (number, ended) = (hubs.last, self.0.stop.child_token());
        let (sender, news) = mpsc::channel(limits.connections.max(1));
        let mut earlier = hubs.remove(&address);
        // Connections that go on still count.
        let room = earlier.as_ref().map(|hub| Arc::clone(&hub.room));
        let room = room.unwrap_or_else(|| Arc::new(Semaphore::new(limits.connections)));
        // Also after it signed in anew. The hub says which passes still work as soon as it is connected.
        let same =
            earlier.as_mut().filter(|hub| hub.guest.as_ref().map(|guest| &guest.owner) == owner.as_ref());
        let passes = same.map(|hub| std::mem::take(&mut hub.passes)).unwrap_or_default();
        if let Some(earlier) = earlier {
            earlier.replaced.cancel();
        }
        if let Some(owner) = owner {
            hubs.owned.entry(owner).or_default().insert(address.clone());
        }
        let (guest_of, replaced) = (guest.clone(), ended.clone());
        let hub =
            Hub { guest: guest_of, about: About::default(), passes, number, news: sender, room, replaced };
        hubs.connected.insert(address.clone(), hub);
        Ok(Registration { relay: self.clone(), address, number, news, ended, guest })
    }

    /// Asks the hub to open the other half of a connection. Someone else's hub looks like one that isn't there.
    pub(crate) fn wait_for(&self, address: &str, guest: Option<&Guest>) -> Result<Waiting> {
        let offline = || Error::not_found("hub_offline", "This hub is not connected.");
        let hubs = lock(&self.0.hubs);
        let owner = |guest: Option<&Guest>| guest.map(|guest| guest.owner.clone());
        let hub = hubs.connected.get(address).filter(|hub| owner(hub.guest.as_ref()) == owner(guest));
        self.open(hub.ok_or_else(offline)?)
    }

    /// For a machine with a pass from this hub. It ends with the token. `None` if the hub gave out no such pass.
    pub(crate) fn wait_with_pass(
        &self,
        address: &str,
        pass: &str,
    ) -> Result<Option<(Waiting, CancellationToken)>> {
        let hubs = lock(&self.0.hubs);
        let found = hubs.connected.get(address).and_then(|hub| Some((hub, hub.passes.find(pass)?)));
        found.map(|(hub, ended)| Ok((self.open(hub)?, ended))).transpose()
    }

    fn open(&self, hub: &Hub) -> Result<Waiting> {
        let full =
            || Error::new(ErrorKind::Limited, "too_many_connections", "This hub has no room for more.");
        let room = Arc::clone(&hub.room).try_acquire_owned().map_err(|_| full())?;
        // Whoever knows the name can take the hub's place, so it can't be guessed.
        let name = Token::generate("connection")?.reveal().to_owned();
        let (sender, other) = oneshot::channel();
        lock(&self.0.waiting).insert(name.clone(), sender);
        let waiting =
            Waiting { relay: self.clone(), name: name.clone(), other, hub: hub.guest.clone(), _room: room };
        hub.news.try_send(name).map_err(|_| full())?;
        Ok(waiting)
    }

    /// Each name works once.
    pub(crate) fn take(&self, name: &str) -> Result<oneshot::Sender<WebSocket>> {
        let gone = || Error::not_found("connection_gone", "Nobody waits for this connection any more.");
        lock(&self.0.waiting).remove(name).ok_or_else(gone)
    }
}

impl Hubs {
    fn remove(&mut self, address: &str) -> Option<Hub> {
        let hub = self.connected.remove(address)?;
        if let Some(guest) = &hub.guest
            && let Some(owned) = self.owned.get_mut(&guest.owner)
        {
            owned.remove(address);
            if owned.is_empty() {
                self.owned.remove(&guest.owner);
            }
        }
        Some(hub)
    }
}

impl Registration {
    pub(crate) fn describe(&self, Said { about, passes }: Said) {
        let mut hubs = lock(&self.relay.0.hubs);
        if let Some(hub) = hubs.connected.get_mut(&self.address).filter(|hub| hub.number == self.number) {
            hub.about = about;
            hub.passes.set(passes);
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut hubs = lock(&self.relay.0.hubs);
        if hubs.connected.get(&self.address).is_some_and(|hub| hub.number == self.number) {
            hubs.remove(&self.address);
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
        Relay::new(Limits { hubs: 1, connections, ..Limits::default() })
    }

    #[test]
    fn a_hub_that_connects_again_replaces_itself_and_only_itself() {
        let relay = relay(1);
        let address = hash_secret(TOKEN);
        let mut first = relay.register(TOKEN, None).unwrap();
        let waiting = relay.wait_for(&address, None).unwrap();
        assert!(first.news.try_recv().is_ok());
        let mut second = relay.register(TOKEN, None).unwrap();
        assert!(first.ended.is_cancelled() && !second.ended.is_cancelled());
        drop(first);
        assert_eq!(relay.wait_for(&address, None).err().unwrap().code(), "too_many_connections");
        drop(waiting);
        let _waiting = relay.wait_for(&address, None).unwrap();
        assert!(second.news.try_recv().is_ok());
        let other = relay.register("another token that is long enough", None);
        assert_eq!(other.err().unwrap().code(), "relay_full");
        drop(second);
        assert_eq!(relay.wait_for(&address, None).err().unwrap().code(), "hub_offline");
    }

    #[test]
    fn a_connection_can_be_taken_once_and_only_while_the_app_waits() {
        let relay = relay(10);
        let mut hub = relay.register(TOKEN, None).unwrap();
        let waiting = relay.wait_for(&hub.address, None).unwrap();
        let name = hub.news.try_recv().unwrap();
        assert!(relay.take(&name).is_ok() && relay.take(&name).is_err());
        drop(waiting);
        drop(relay.wait_for(&hub.address, None).unwrap());
        assert!(relay.take(&hub.news.try_recv().unwrap()).is_err());
        assert!(lock(&relay.0.waiting).is_empty());
    }

    #[test]
    fn a_relay_can_be_for_some_hubs_only() {
        let allowed = Some(BTreeSet::from([hash_secret(TOKEN)]));
        let relay = Relay::new(Limits { allowed, ..Limits::default() });
        assert!(relay.register(TOKEN, None).is_ok());
        let other = relay.register("another token that is long enough", None);
        assert_eq!(other.err().unwrap().code(), "not_allowed");
        assert_eq!(relay.register("short", None).err().unwrap().code(), "weak_token");
    }

    fn guest(owner: &str) -> Guest {
        Guest { owner: owner.into(), open: Arc::new(Open { ended: CancellationToken::new() }) }
    }

    #[test]
    fn people_see_and_reach_only_their_own_hubs() {
        let relay = Relay::new(Limits { hubs_each: 1, ..Limits::default() });
        let (alice, bob) = (guest("alice"), guest("bob"));
        let hub = relay.register(TOKEN, Some(alice.clone())).unwrap();
        let about = About { name: "home".into(), version: "1".into() };
        hub.describe(Said { about, passes: vec![] });
        assert_eq!(relay.hubs_of(&alice)[0].1.name, "home");
        assert_eq!(relay.hubs_of(&bob).len(), 0);
        let foreign = relay.wait_for(&hub.address, Some(&bob)).err().unwrap();
        let missing = relay.wait_for("missing", Some(&bob)).err().unwrap();
        assert_eq!((foreign.code(), foreign.message()), (missing.code(), missing.message()));
        assert!(relay.wait_for(&hub.address, None).is_err());
        assert!(relay.wait_for(&hub.address, Some(&guest("alice"))).is_ok());
        let second = relay.register("another token that is long enough", Some(alice.clone()));
        assert_eq!(second.err().unwrap().code(), "too_many_hubs");
        let again = relay.register(TOKEN, Some(alice.clone())).unwrap();
        drop(hub);
        assert_eq!(relay.hubs_of(&alice).len(), 1, "the earlier connection takes nothing with it");
        // The same hub, after its user signed in as someone else.
        let moved = relay.register(TOKEN, Some(bob.clone())).unwrap();
        assert!(relay.hubs_of(&alice).is_empty() && relay.hubs_of(&bob).len() == 1);
        drop((again, moved));
        assert!(lock(&relay.0.hubs).owned.is_empty());
    }
}
