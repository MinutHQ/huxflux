//! What the user can write into `settings.json`.

use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf};

use huxflux_hub::Limits;
use huxflux_pages::{Driver, Programs};
use serde::Deserialize;
use url::Url;

/// Content of `settings.json`. Arguments and the environment go before it.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct SettingsFile {
    pub(crate) listen: Option<SocketAddr>,
    pub(crate) hub: Option<Url>,
    /// Where sandboxes elsewhere reach this hub, such as `https://hub.example.com`. Otherwise they use its relay.
    pub(crate) address: Option<Url>,
    /// Has `huxflux` and `hux` for Linux, if this computer runs something else.
    pub(crate) linux_programs: Option<PathBuf>,
    /// More coding agents, or other ways to start the known ones.
    pub(crate) harnesses: Vec<serde_json::Value>,
    /// Where an agent is, by name, if it isn't in `PATH`.
    pub(crate) programs: BTreeMap<String, PathBuf>,
    /// For the files that the hub stores.
    pub(crate) files: FileLimits,
    /// Where the browser for agents is, if it isn't in one of the usual places.
    pub(crate) browser: Programs,
    /// What controls that browser, instead of the built-in choice.
    pub(crate) browser_driver: Option<Driver>,
    /// For those who make their own versions.
    pub(crate) updates: Option<OwnUpdates>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OwnUpdates {
    /// Where `server-stable/release.json` is.
    pub(crate) from: Url,
    /// The public key that checks it, made with minisign.
    pub(crate) key: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct FileLimits {
    pub(crate) max_file_mb: Option<u32>,
    pub(crate) max_total_gb: Option<u32>,
}

impl FileLimits {
    pub(crate) fn limits(self) -> Limits {
        let default = Limits::default();
        Limits {
            max_file: self.max_file_mb.map_or(default.max_file, |size| u64::from(size) << 20),
            max_total: self.max_total_gb.map_or(default.max_total, |size| u64::from(size) << 30),
        }
    }
}
