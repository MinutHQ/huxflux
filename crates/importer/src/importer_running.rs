//! Finds out if the earlier version runs. Both must never work in the same folders.

use std::{collections::BTreeSet, path::Path, time::Duration};

use huxflux_kernel::{Error, Result};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;

use crate::importer_folder::json;

/// It answers from this computer, or not at all.
const PATIENCE: Duration = Duration::from_secs(2);
/// It tries the next port if one is taken, so many times.
const TRIES: u16 = 10;
const DEFAULT: u16 = 4321;

/// Where to look for it, besides what its own files say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ports(pub Vec<u16>);

impl Default for Ports {
    fn default() -> Self {
        Self((DEFAULT..DEFAULT + TRIES).collect())
    }
}

pub(crate) async fn check_stopped(folder: &Path, ports: &Ports) -> Result<()> {
    if !is_running(folder, ports).await? {
        return Ok(());
    }
    let text = "The earlier Huxflux is running. Stop it first with its own command, \"huxflux stop\", and turn off \
                its service if you use that, so that both never work in the same folders.";
    Err(Error::conflict("earlier_is_running", text))
}

pub(crate) async fn is_running(folder: &Path, ports: &Ports) -> Result<bool> {
    // A proxy could answer in its place.
    let http = Client::builder().no_proxy().redirect(Policy::none()).timeout(PATIENCE).build()?;
    for port in named(folder).await.into_iter().chain(ports.0.iter().copied()).collect::<BTreeSet<_>>() {
        let Ok(response) = http.get(format!("http://127.0.0.1:{port}/health")).send().await else { continue };
        let health: Value = response.json().await.unwrap_or_default();
        if health.get("status").and_then(Value::as_str) == Some("ok") && health.get("version").is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn named(folder: &Path) -> Vec<u16> {
    let port = |value: &Value| u16::try_from(value.get("port")?.as_u64()?).ok();
    let saved = tokio::fs::read_to_string(folder.join("server.port")).await.unwrap_or_default();
    let mut ports: Vec<u16> = saved.trim().parse().into_iter().collect();
    ports.extend(port(&json(&folder.join("connection.json")).await));
    if let Some(first) = port(&json(&folder.join("config.json")).await) {
        ports.extend((0..TRIES).filter_map(|more| first.checked_add(more)));
    }
    ports
}
