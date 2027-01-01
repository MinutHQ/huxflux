use std::sync::{Arc, Mutex, PoisonError};

use huxflux_access::Attempts;
use huxflux_kernel::{Error, MachineId, Result, Token, hash_secret, is_protected};
use huxflux_tunnel::{Identity, PublicKey, SignedIn};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use url::Url;
use utoipa::ToSchema;

use crate::remote_outside_model::{Doorway, Outside};

/// Enough that no two hubs have the same.
const MARK: usize = 16;

/// The relay that the user chose.
#[derive(Clone, PartialEq, Eq)]
pub struct Relay {
    pub url: Url,
    pub(crate) token: String,
    /// At a relay that asks who somebody is.
    pub(crate) signed_in: Option<SignedIn>,
}

impl Relay {
    /// Where apps find this hub at the relay. Not a secret, but nobody can guess it.
    pub fn hub(&self) -> String {
        hash_secret(&self.token)
    }

    /// Lets one machine through a relay that asks who somebody is, for as long as the hub names it there. The hub itself
    /// still asks for the machine's own token. Nothing saves it, because it is the same each time.
    pub(crate) fn pass(&self, machine: MachineId) -> Token {
        hash_secret(&format!("machine {machine} {}", self.token)).into()
    }

    pub(crate) fn address(&self, path: &[&str]) -> Result<Url> {
        let mut address = self.url.clone();
        address.path_segments_mut().map_err(|()| invalid())?.pop_if_empty().push("v1").extend(path);
        Ok(address)
    }
}

pub(crate) fn check_url(text: &str) -> Result<Url> {
    Url::parse(text).ok().filter(is_protected).ok_or_else(invalid)
}

fn invalid() -> Error {
    Error::invalid("invalid_relay", "The address of a relay must start with https.")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
#[schema(as = RemoteState)]
pub enum State {
    /// The hub can be reached only in its own network.
    #[default]
    Off,
    /// It keeps trying.
    Connecting {
        problem: Option<String>,
    },
    Connected,
    /// The relay asks who the user is. Sign in with `POST /v1/remote/sign-in`.
    SignedOut,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Remote)]
pub struct Overview {
    pub relay: Option<String>,
    /// Where apps find this hub at the relay.
    pub hub: Option<String>,
    /// The email address with which the hub is signed in at the relay.
    pub account: Option<String>,
    /// Shows an app that it is this hub that answers.
    pub key: PublicKey,
    /// The web address for agents outside.
    pub outside: Outside,
    #[serde(flatten)]
    pub state: State,
}

/// The machines that may come through a relay without a sign-in of their own.
#[derive(Clone, Copy)]
pub struct Admitted {
    pub machines: fn(&Connection) -> Result<Vec<MachineId>>,
    /// Of the events after which there may be others.
    pub topic: &'static str,
}

/// What the user's devices hear from a relay if this hub is away for too long.
#[async_trait::async_trait]
pub trait LastWords: Send + Sync + 'static {
    /// For the relay, which can't read what is for the devices. Null if nobody wants to hear it.
    async fn current(&self) -> Result<Value>;

    /// Whether there may be others after an event about this.
    fn depend_on(&self, topic: &str) -> bool;

    /// The hub is back, and its devices may have been told. `mark` is that of the words.
    async fn told(&self, mark: &str) -> Result<()>;
}

/// Nobody hears anything.
#[async_trait::async_trait]
impl LastWords for () {
    async fn current(&self) -> Result<Value> {
        Ok(Value::Null)
    }

    fn depend_on(&self, _topic: &str) -> bool {
        false
    }

    async fn told(&self, _mark: &str) -> Result<()> {
        Ok(())
    }
}

/// Shared between the connection to the relay and the API.
#[derive(Clone)]
pub struct Remote {
    pub(crate) identity: Identity,
    pub(crate) attempts: Arc<Attempts>,
    /// With the hub's address at the relay that it is about.
    state: Arc<Mutex<(Option<String>, State)>>,
    signing_in: Arc<Mutex<CancellationToken>>,
    /// There may be one more to end at the relay.
    pub(crate) sign_in_ended: Arc<Notify>,
    pub(crate) doorway: Doorway,
}

impl Remote {
    /// `attempts` limits wrong pairing codes, together with those that come directly.
    pub fn new(identity: Identity, attempts: Arc<Attempts>) -> Self {
        Self {
            identity,
            attempts,
            state: Arc::default(),
            signing_in: Arc::default(),
            sign_in_ended: Arc::default(),
            doorway: Doorway::default(),
        }
    }

    /// Tells this hub from others, for as long as it has its key. Not a secret.
    pub fn mark(&self) -> String {
        hash_secret(&self.identity.public().to_string()).chars().take(MARK).collect()
    }

    /// `hub` is its address at the relay that is chosen now. The connection may not know about it yet.
    pub(crate) fn state(&self, hub: Option<&str>) -> State {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match hub {
            hub if hub == state.0.as_deref() => state.1.clone(),
            Some(_) => State::Connecting { problem: None },
            None => State::Off,
        }
    }

    /// Ends an earlier sign-in that still waits. The new one ends with what this returns.
    pub(crate) fn next_sign_in(&self) -> CancellationToken {
        let next = CancellationToken::new();
        let mut signing_in = self.signing_in.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *signing_in, next.clone()).cancel();
        next
    }

    /// Whether it is different from before.
    pub(crate) fn set_state(&self, hub: Option<String>, new: State) -> bool {
        let new = (hub, new);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *state != new;
        *state = new;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_needs_a_protected_address() {
        assert!(check_url("https://relay.example").is_ok() && check_url("http://127.0.0.1:1").is_ok());
        for wrong in ["http://relay.example", "relay.example", "", "ftp://127.0.0.1"] {
            assert_eq!(check_url(wrong).unwrap_err().code(), "invalid_relay");
        }
    }

    #[test]
    fn a_relay_may_be_below_another_address_and_never_learns_more_than_its_token() {
        let relay = |url| Relay { url: check_url(url).unwrap(), token: "secret".into(), signed_in: None };
        for url in ["https://example.com/relay", "https://example.com/relay/"] {
            let address = relay(url).address(&["hub"]).unwrap();
            assert_eq!(address.as_str(), "https://example.com/relay/v1/hub");
        }
        assert_ne!(relay("https://example.com").hub(), "secret");
    }

    #[test]
    fn what_is_known_about_another_relay_is_not_said_about_this_one() {
        let identity = Identity::new(&Identity::generate().unwrap()).unwrap();
        let remote = Remote::new(identity, Arc::default());
        assert_eq!(remote.state(None), State::Off);
        assert!(remote.set_state(Some("one".into()), State::Connected));
        assert!(!remote.set_state(Some("one".into()), State::Connected));
        assert_eq!(remote.state(Some("one")), State::Connected);
        assert_eq!(remote.state(Some("two")), State::Connecting { problem: None });
        assert_eq!(remote.state(None), State::Off);
        let first = remote.next_sign_in();
        let second = remote.next_sign_in();
        assert!(first.is_cancelled() && !second.is_cancelled());
    }
}
