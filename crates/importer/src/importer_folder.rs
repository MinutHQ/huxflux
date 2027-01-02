//! What is in the earlier version's folder besides its database. Secrets are only noticed, never kept or shown.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use huxflux_kernel::{Error, Result};
use serde_json::Value;
use tokio::fs;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// What the user has to enter again, or can.
    pub(crate) again: Vec<String>,
    pub(crate) default_harness: Option<String>,
    /// Where the tickets of its tasks are.
    pub(crate) tickets: Option<String>,
}

pub(crate) fn check_folder(folder: &str) -> Result<&Path> {
    let path = Path::new(folder);
    if path.is_absolute() {
        return Ok(path);
    }
    Err(Error::invalid("invalid_folder", "Give the whole path of the earlier version's folder."))
}

pub(crate) async fn look(folder: &Path) -> Found {
    let settings = json(&folder.join("settings.json")).await;
    let config = json(&folder.join("config.json")).await;
    let has = |value: &Value, name: &str| {
        value.get(name).and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty())
    };
    let is_there = async |name: &str| fs::try_exists(folder.join(name)).await.unwrap_or(false);
    let mut again =
        vec!["Your devices: pair each app with this hub. Earlier access isn't taken over.".to_owned()];
    if has(&settings, "jiraApiToken") {
        again.push(
            "Jira: this hub doesn't read tickets itself. Your tasks keep their links, and agents use Atlassian's \
             own command line or MCP server, once you have set it up for them."
                .into(),
        );
    }
    if is_there("proxy-auth.json").await || has(&config, "proxyUrl") {
        again.push("Remote access: sign in to the relay again.".into());
    }
    if is_there("env").await {
        again.push(
            "Environment variables: the earlier version has a file \"env\" that can hold keys. Set the ones that \
             you still need where you start this hub."
                .into(),
        );
    }
    let default_harness = settings.get("defaultProvider").and_then(Value::as_str).map(ToOwned::to_owned);
    let tickets = settings.get("jiraBaseUrl").and_then(Value::as_str).map(ToOwned::to_owned);
    Found { again, default_harness, tickets }
}

/// Null if it is missing or damaged. Nothing in these files is needed.
pub(crate) async fn json(file: &Path) -> Value {
    let text = fs::read_to_string(file).await.unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Those folders that are still there. With `true`, one also has to be under version control.
pub(crate) async fn usable(folders: BTreeMap<String, bool>) -> BTreeSet<String> {
    let mut usable = BTreeSet::new();
    for (folder, is_versioned) in folders {
        let path = Path::new(&folder);
        let is_folder = path.is_absolute() && fs::metadata(path).await.is_ok_and(|found| found.is_dir());
        if is_folder && (!is_versioned || fs::try_exists(path.join(".git")).await.unwrap_or(false)) {
            usable.insert(folder);
        }
    }
    usable
}
