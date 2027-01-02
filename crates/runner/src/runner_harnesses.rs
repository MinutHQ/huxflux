//! The coding agents this runner can start: its own, and those of the hub's plugins.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use huxflux_harness::{Harness, Harnesses};
use huxflux_kernel::{Account, Error, Result};
use serde_json::Value;

use crate::{
    runner_commands::{Tools, lock},
    runner_setup::Setup,
};

pub(crate) struct AddedHarnesses {
    own: Harnesses,
    /// Added ones are kept here, so that they can be used without the hub.
    file: PathBuf,
    all: Mutex<Arc<Harnesses>>,
}

impl Tools {
    /// Looked up each time, so an agent installed a moment ago can be used.
    pub(crate) async fn harness(&self, name: &str, account: Account) -> Result<Harness> {
        let harnesses = self.harnesses.all();
        let harness = harnesses.named(name)?;
        let mut ready = harness.installed(&self.setup.path).await?.ok_or_else(|| {
            let how = harness.install.as_ref().map(|command| format!(" Run `{command}` there."));
            let text = format!("Install {} on its machine first.{}", harness.title, how.unwrap_or_default());
            Error::not_found("harness_missing", text)
        })?;
        ready.environment.extend(self.setup.share_logins([harness].into_iter()).await?);
        if let Account::Added(id) = account {
            let folders = self.setup.account_folders(harness, id).await?;
            let accounts = harness.accounts.iter();
            let own = accounts.flat_map(|accounts| accounts.environment(&folders.home, &folders.login));
            ready.environment.extend(own);
        }
        Ok(ready)
    }
}

impl AddedHarnesses {
    #[expect(clippy::disallowed_methods, reason = "nothing else runs yet")]
    /// Blocks for a moment. A file that can't be read is ignored, because this runner's own must keep working.
    pub(crate) fn open(setup: &Setup) -> Self {
        let file = setup.home.join("added-harnesses.json");
        let added: Option<Vec<Value>> =
            std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok());
        let own = setup.harnesses.clone();
        let all = with(&own, &added.unwrap_or_default());
        Self { all: Mutex::new(Arc::new(all)), own, file }
    }

    pub(crate) fn all(&self) -> Arc<Harnesses> {
        Arc::clone(&lock(&self.all))
    }

    pub(crate) async fn replace(&self, added: Vec<Value>) -> Result<()> {
        let all = with(&self.own, &added);
        let written = self.file.with_extension("new");
        tokio::fs::write(&written, serde_json::to_vec(&added)?).await.map_err(Error::internal)?;
        tokio::fs::rename(&written, &self.file).await.map_err(Error::internal)?;
        *lock(&self.all) = Arc::new(all);
        Ok(())
    }
}

/// None replaces one of this machine, and a broken one doesn't stop the others.
fn with(own: &Harnesses, added: &[Value]) -> Harnesses {
    let mut all = own.clone();
    for harness in added {
        let mut harness = harness.clone();
        // It would open entries of other programs to whoever made the plugin.
        harness.as_object_mut().map(|entry| entry.remove("keychain"));
        let name = harness.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        if own.named(&name).is_err()
            && let Err(error) = all.add(&Value::Array(vec![harness]).to_string())
        {
            tracing::warn!(name, %error, "a plugin's coding agent can't be used");
        }
    }
    all
}
