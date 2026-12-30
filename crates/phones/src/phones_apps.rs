//! The apps of whoever publishes them, with the keys that their platforms gave.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, bail, ensure};
use huxflux_kernel::is_protected;
use serde::Deserialize;
use url::Url;

use crate::{
    phones_apple::Apple,
    phones_google::{Account, Google},
    phones_platform::{AppId, Platform, Sender},
    phones_signing::SigningKey,
};

const APPLE: &str = "https://api.push.apple.com";
const APPLE_SANDBOX: &str = "https://api.sandbox.push.apple.com";
const GOOGLE: &str = "https://fcm.googleapis.com";

pub struct Apps(BTreeMap<AppId, Box<dyn Sender>>);

#[derive(Deserialize)]
struct Entry {
    #[serde(flatten)]
    id: AppId,
    /// Next to the file that lists the apps, if it is not a full path.
    key_file: String,
    #[serde(default)]
    key_id: String,
    #[serde(default)]
    team_id: String,
    /// For tests.
    service: Option<Url>,
}

impl Apps {
    pub async fn read(file: &Path) -> anyhow::Result<Self> {
        let text = tokio::fs::read(file).await.with_context(|| format!("read {}", file.display()))?;
        let entries: Vec<Entry> =
            serde_json::from_slice(&text).with_context(|| format!("{} is wrong", file.display()))?;
        let mut apps = BTreeMap::new();
        for entry in entries {
            let path = file.parent().unwrap_or(Path::new("")).join(&entry.key_file);
            let key = tokio::fs::read_to_string(&path);
            let key = key.await.with_context(|| format!("read the key {}", path.display()))?;
            let id = entry.id.clone();
            let sender = sender(entry, &key).with_context(|| format!("the app {}", id.app))?;
            ensure!(apps.insert(id.clone(), sender).is_none(), "the app {} is there twice", id.app);
        }
        ensure!(!apps.is_empty(), "{} has no apps", file.display());
        Ok(Self(apps))
    }

    pub(crate) fn get(&self, id: &AppId) -> Option<&dyn Sender> {
        self.0.get(id).map(Box::as_ref)
    }
}

/// Nothing here may repeat the key in an error.
fn sender(entry: Entry, key: &str) -> anyhow::Result<Box<dyn Sender>> {
    let AppId { platform, app, sandbox } = entry.id;
    let usual = match (platform, sandbox) {
        (Platform::Apple, false) => APPLE,
        (Platform::Apple, true) => APPLE_SANDBOX,
        (Platform::Google, false) => GOOGLE,
        (Platform::Google, true) => bail!("only Apple has a sandbox"),
    };
    let service = match entry.service {
        Some(service) => service,
        None => usual.parse()?,
    };
    ensure!(is_protected(&service), "the address of the service must start with https");
    match platform {
        Platform::Apple => {
            let key = SigningKey::es256(key).context("the key is not a .p8 file from Apple")?;
            let (key_id, team_id) = (entry.key_id, entry.team_id);
            ensure!(!key_id.is_empty() && !team_id.is_empty(), "Apple needs key_id and team_id");
            Ok(Box::new(Apple::new(service, app, key, key_id, team_id)?))
        }
        Platform::Google => {
            let account: Account = serde_json::from_str(key)
                .ok()
                .context("the key is not the JSON file of a service account")?;
            ensure!(is_protected(&account.token_uri), "the token address must start with https");
            let key = SigningKey::rs256(&account.private_key).context("the private key is damaged")?;
            Ok(Box::new(Google::new(&service, app, account, key)?))
        }
    }
}
