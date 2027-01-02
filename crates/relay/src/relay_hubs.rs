//! Which hubs are connected, and which apps wait for one. Nothing of it is saved.
//! With sign-in, each hub belongs to the person who signed it in.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use axum::extract::ws::WebSocket;
use huxflux_kernel::{Clock, Error, ErrorKind, Result, Token, hash_secret};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{
    relay_guests::{Guest, Open},
    relay_last_words::{Absences, Back, LastWords},
    relay_limits::Limits,
    relay_names::Names,
    relay_passes::{About, Passes, Said},
    relay_sign_in::SignIn,
    relay_store::Session,
};

/// How long connections get to end when the relay stops.
pub const GRACE: Duration = Duration::from_secs(3);
/// Shorter ones could be guessed. The hub makes longer ones.
const SHORTEST_TOKEN: usize = 32;

#[derive(Clone)]
pub struct Relay(Arc<Inner>);

struct Inner {
    limits: Limits,
    /// Without it, nobody has to sign in.
    sign_in: Option<SignIn>,
    open: Mutex<HashMap<i64, Weak<Open>>>,
    hubs: Mutex<Hubs>,
    waiting: Mutex<HashMap<String, oneshot::Sender<WebSocket>>>,
    absences: Absences,
    stop: CancellationToken,
}

#[derive(Default)]
struct Hubs {
    connected: HashMap<String, Hub>,
    /// The addresses of each person's hubs.
    owned: HashMap<String, BTreeSet<String>>,
    /// The addresses of hubs that strangers may reach, by the name below our domain.
    named: HashMap<String, String>,
    last: u64,
}

struct Hub {
    guest: Option<Guest>,
    about: About,
    passes: Passes,
    /// Tells a new connection of the same hub from the earlier one.
    number: u64,
    apps: Entrance,
    strangers: Entrance,
    /// While the hub lets strangers come. Their connections end with it.
    open_to_strangers: Option<CancellationToken>,
    replaced: CancellationToken,
    words: LastWords,
}

/// Apps and strangers have one each, so that strangers can't take the room of apps.
struct Entrance {
    /// Gets the name of each connection that someone opened.
    news: mpsc::Sender<String>,
    room: Arc<Semaphore>,
}

impl Entrance {
    /// Connections that go on after the hub connected again still count.
    fn new(size: usize, earlier: Option<&Self>) -> (Self, mpsc::Receiver<String>) {
        let (news, receiver) = mpsc::channel(size.max(1));
        let room = earlier.map(|earlier| Arc::clone(&earlier.room));
        (Self { news, room: room.unwrap_or_else(|| Arc::new(Semaphore::new(size))) }, receiver)
    }
}

/// A connected hub. It is forgotten when this is dropped.
pub(crate) struct Registration {
    relay: Relay,
    address: String,
    number: u64,
    pub(crate) news: mpsc::Receiver<String>,
    pub(crate) strangers: mpsc::Receiver<String>,
    /// The hub connected again, or the relay stops.
    pub(crate) ended: CancellationToken,
    pub(crate) guest: Option<Guest>,
    /// What the user's devices may have heard while it was away.
    pub(crate) told: Option<String>,
}

/// An app or a stranger that waits for its hub to open the other half.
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
        let absences = Absences::new(limits.away, limits.push_anywhere);
        let stop = CancellationToken::new();
        Self(Arc::new(Inner { limits, sign_in, open, hubs, waiting, absences, stop }))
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
            let open = Arc::new(Open::default());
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

    /// Tells the devices of hubs that are away for too long. Call it often.
    pub async fn tell_of_absences(&self) {
        if let Err(error) = self.0.absences.tell(Clock::default().now_ms()).await {
            tracing::error!("no device can be told about hubs that are away: {error}");
        }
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
        let mut earlier = hubs.remove(&address);
        let Back { words, told } = self.0.absences.back(&address);
        let words = earlier.as_mut().map_or(words, |hub| std::mem::take(&mut hub.words));
        let (apps, news) = Entrance::new(limits.connections, earlier.as_ref().map(|hub| &hub.apps));
        let before = earlier.as_ref().map(|hub| &hub.strangers);
        let (strangers, news_of_strangers) = Entrance::new(limits.visitors, before);
        // Also after it signed in anew. The hub says who may still come as soon as it is connected.
        let same =
            earlier.as_mut().filter(|hub| hub.guest.as_ref().map(|guest| &guest.owner) == owner.as_ref());
        let kept = same.map(|hub| (std::mem::take(&mut hub.passes), hub.open_to_strangers.take()));
        let (passes, open_to_strangers) = kept.unwrap_or_default();
        if let Some(earlier) = earlier {
            earlier.replaced.cancel();
        }
        if let Some(owner) = owner {
            hubs.owned.entry(owner).or_default().insert(address.clone());
        }
        let (guest_of, replaced) = (guest.clone(), ended.clone());
        if open_to_strangers.is_some() {
            hubs.named.insert(Names::name_of(&address), address.clone());
        }
        let about = About::default();
        let hub = Hub {
            guest: guest_of,
            about,
            passes,
            number,
            apps,
            strangers,
            open_to_strangers,
            replaced,
            words,
        };
        hubs.connected.insert(address.clone(), hub);
        let (relay, strangers) = (self.clone(), news_of_strangers);
        Ok(Registration { relay, address, number, news, strangers, ended, guest, told })
    }

    /// Asks the hub to open the other half of a connection. Someone else's hub looks like one that isn't there.
    pub(crate) fn wait_for(&self, address: &str, guest: Option<&Guest>) -> Result<Waiting> {
        let offline = || Error::not_found("hub_offline", "This hub is not connected.");
        let hubs = lock(&self.0.hubs);
        let owner = |guest: Option<&Guest>| guest.map(|guest| guest.owner.clone());
        let hub = hubs.connected.get(address).filter(|hub| owner(hub.guest.as_ref()) == owner(guest));
        let hub = hub.ok_or_else(offline)?;
        self.open(hub, &hub.apps)
    }

    pub(crate) fn names(&self) -> Option<&Names> {
        self.0.limits.names.as_ref()
    }

    /// For anyone who comes to the web address of a hub. It ends with the token. `None` if no hub that is connected and
    /// wants strangers has this name.
    pub(crate) fn wait_as_stranger(&self, name: &str) -> Option<Result<(Waiting, CancellationToken)>> {
        let hubs = lock(&self.0.hubs);
        let hub = hubs.connected.get(hubs.named.get(name)?)?;
        let open = hub.open_to_strangers.clone()?;
        Some(self.open(hub, &hub.strangers).map(|waiting| (waiting, open)))
    }

    /// For a machine with a pass from this hub. It ends with the token. `None` if the hub gave out no such pass.
    pub(crate) fn wait_with_pass(
        &self,
        address: &str,
        pass: &str,
    ) -> Result<Option<(Waiting, CancellationToken)>> {
        let hubs = lock(&self.0.hubs);
        let found = hubs.connected.get(address).and_then(|hub| Some((hub, hub.passes.find(pass)?)));
        found.map(|(hub, ended)| Ok((self.open(hub, &hub.apps)?, ended))).transpose()
    }

    fn open(&self, hub: &Hub, entrance: &Entrance) -> Result<Waiting> {
        let full =
            || Error::new(ErrorKind::Limited, "too_many_connections", "This hub has no room for more.");
        let room = Arc::clone(&entrance.room).try_acquire_owned().map_err(|_| full())?;
        // Whoever knows the name can take the hub's place, so it can't be guessed.
        let name = Token::generate("connection")?.reveal().to_owned();
        let (sender, other) = oneshot::channel();
        lock(&self.0.waiting).insert(name.clone(), sender);
        let waiting =
            Waiting { relay: self.clone(), name: name.clone(), other, hub: hub.guest.clone(), _room: room };
        entrance.news.try_send(name).map_err(|_| full())?;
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
        if hub.open_to_strangers.is_some() {
            self.named.remove(&Names::name_of(address));
        }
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
    pub(crate) fn describe(&self, Said { about, passes, outside }: Said) {
        let mut hubs = lock(&self.relay.0.hubs);
        let hubs = &mut *hubs;
        let hub = hubs.connected.get_mut(&self.address).filter(|hub| hub.number == self.number);
        let Some(hub) = hub else { return };
        hub.about = about;
        hub.passes.set(passes);
        if outside && self.relay.names().is_some() {
            hub.open_to_strangers.get_or_insert_default();
            hubs.named.insert(Names::name_of(&self.address), self.address.clone());
        } else if let Some(open) = hub.open_to_strangers.take() {
            open.cancel();
            hubs.named.remove(&Names::name_of(&self.address));
        }
    }

    /// Replaces what it left before.
    pub(crate) fn leave(&self, words: LastWords) {
        let mut hubs = lock(&self.relay.0.hubs);
        if let Some(hub) = hubs.connected.get_mut(&self.address).filter(|hub| hub.number == self.number) {
            hub.words = words;
        }
    }

    /// Where strangers reach this hub. `None` if this relay gives no names.
    pub(crate) fn web_address(&self) -> Option<String> {
        Some(self.relay.names()?.address_of(&self.address))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut hubs = lock(&self.relay.0.hubs);
        if hubs.connected.get(&self.address).is_some_and(|hub| hub.number == self.number)
            && let Some(Hub { guest, words, .. }) = hubs.remove(&self.address)
        {
            self.relay.0.absences.left(&self.address, guest, words);
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        lock(&self.relay.0.waiting).remove(&self.name);
    }
}

#[cfg(test)]
#[path = "relay_hubs_tests.rs"]
mod tests;
