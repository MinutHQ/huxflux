use std::sync::{Arc, Mutex, PoisonError};

use huxflux_access::Attempts;
use huxflux_kernel::{Error, Result, hash_secret, is_protected};
use huxflux_tunnel::{Identity, PublicKey};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;

/// The relay that the user chose.
#[derive(Clone, PartialEq, Eq)]
pub struct Relay {
    pub url: Url,
    pub(crate) token: String,
}

impl Relay {
    /// Where apps find this hub at the relay. Not a secret, but nobody can guess it.
    pub fn hub(&self) -> String {
        hash_secret(&self.token)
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Remote)]
pub struct Overview {
    pub relay: Option<String>,
    /// Where apps find this hub at the relay.
    pub hub: Option<String>,
    /// Shows an app that it is this hub that answers.
    pub key: PublicKey,
    #[serde(flatten)]
    pub state: State,
}

/// Shared between the connection to the relay and the API.
#[derive(Clone)]
pub struct Remote {
    pub(crate) identity: Identity,
    pub(crate) attempts: Arc<Attempts>,
    state: Arc<Mutex<State>>,
}

impl Remote {
    /// `attempts` limits wrong pairing codes, together with those that come directly.
    pub fn new(identity: Identity, attempts: Arc<Attempts>) -> Self {
        Self { identity, attempts, state: Arc::default() }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether it is different from before.
    pub(crate) fn set_state(&self, new: State) -> bool {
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
        let relay = |url| Relay { url: check_url(url).unwrap(), token: "secret".into() };
        for url in ["https://example.com/relay", "https://example.com/relay/"] {
            let address = relay(url).address(&["hub"]).unwrap();
            assert_eq!(address.as_str(), "https://example.com/relay/v1/hub");
        }
        assert_ne!(relay("https://example.com").hub(), "secret");
    }
}
