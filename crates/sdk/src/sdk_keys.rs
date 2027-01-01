//! What has to stay secret, in the one place for it that the app gives.

use std::{collections::BTreeMap, sync::Arc};

use aws_lc_rs::rand;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_tunnel::PublicKey;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use url::Url;

use crate::{
    sdk_problem::{Problem, Result},
    sdk_work::blocking,
};

/// Keeps one secret in the system's keychain. The SDK never writes it anywhere itself. Both can take their time.
///
/// An error from `read` is not the same as `None`, which means that there is nothing yet: it would pair again.
pub trait Keys: Send + Sync {
    fn read(&self) -> Result<Option<Vec<u8>>>;
    /// Replaces the last one.
    fn save(&self, secret: Vec<u8>) -> Result<()>;
}

/// Bytes as text in the saved secret.
pub(crate) type Encoded = String;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Secrets {
    /// For everything that the SDK writes to the disk.
    pub(crate) disk: Encoded,
    pub(crate) hubs: BTreeMap<String, SavedHub>,
    /// Sign-ins, by the address of the relay.
    #[serde(default)]
    pub(crate) relays: BTreeMap<Url, String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedHub {
    pub(crate) token: String,
    /// What the hub calls this app. Unknown if it was given a token.
    pub(crate) client: Option<String>,
    pub(crate) home: Option<Url>,
    pub(crate) relay: Option<AtRelay>,
    /// The private key of this app.
    pub(crate) identity: Encoded,
    pub(crate) push: Option<PushKeys>,
}

/// Where a relay has the hub, and how to know that it is this hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AtRelay {
    pub(crate) url: Url,
    pub(crate) hub: String,
    pub(crate) key: PublicKey,
}

/// Opens notifications from one hub.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PushKeys {
    pub(crate) private: Encoded,
    pub(crate) auth: Encoded,
    /// Where the push service takes messages for this phone. To end it there when the hub is removed.
    #[serde(default)]
    pub(crate) endpoint: Option<String>,
}

pub(crate) struct Vault {
    keys: Arc<dyn Keys>,
    secrets: Mutex<Secrets>,
}

pub(crate) fn encode(bytes: &[u8]) -> Encoded {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn decode(text: &str) -> Result<Vec<u8>> {
    BASE64_URL_SAFE_NO_PAD.decode(text).map_err(|_| damaged())
}

pub(crate) fn random<const LENGTH: usize>() -> Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    rand::fill(&mut bytes).map_err(Problem::internal)?;
    Ok(bytes)
}

fn damaged() -> Problem {
    Problem::new("keys_unavailable", "The saved keys of this app can't be read.")
}

/// Waits for the keychain, so it is only for threads that may.
pub(crate) fn read(keys: &dyn Keys) -> Result<Option<Secrets>> {
    let Some(secret) = keys.read()? else { return Ok(None) };
    serde_json::from_slice(&secret).map(Some).map_err(|_| damaged())
}

impl Vault {
    pub(crate) async fn open(keys: Arc<dyn Keys>) -> Result<Self> {
        let used = Arc::clone(&keys);
        let secrets = match blocking(move || read(&*used)).await? {
            Some(secrets) => secrets,
            None => {
                Secrets { disk: encode(&random::<32>()?), hubs: BTreeMap::new(), relays: BTreeMap::new() }
            }
        };
        Ok(Self { keys, secrets: Mutex::new(secrets) })
    }

    pub(crate) async fn secrets(&self) -> Secrets {
        self.secrets.lock().await.clone()
    }

    /// Nothing changes if it can't be saved.
    pub(crate) async fn change<T>(&self, change: impl FnOnce(&mut Secrets) -> T) -> Result<T> {
        let mut secrets = self.secrets.lock().await;
        let mut new = secrets.clone();
        let result = change(&mut new);
        let (keys, text) = (Arc::clone(&self.keys), serde_json::to_vec(&new).map_err(Problem::internal)?);
        blocking(move || keys.save(text)).await?;
        *secrets = new;
        Ok(result)
    }
}
