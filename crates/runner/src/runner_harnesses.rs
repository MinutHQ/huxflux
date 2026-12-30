//! The coding agents this runner can start: its own, and those of the hub's plugins.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use huxflux_harness::Harnesses;
use huxflux_kernel::{Error, Result};
use serde_json::Value;

use crate::runner_commands::{Setup, lock};

pub(crate) struct AddedHarnesses {
    own: Harnesses,
    /// Added ones are kept here, so that they can be used without the hub.
    file: PathBuf,
    all: Mutex<Arc<Harnesses>>,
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
        let name = harness.get("name").and_then(Value::as_str).unwrap_or_default();
        if own.named(name).is_err()
            && let Err(error) = all.add(&Value::Array(vec![harness.clone()]).to_string())
        {
            tracing::warn!(name, %error, "a plugin's coding agent can't be used");
        }
    }
    all
}
