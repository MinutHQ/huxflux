use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

use huxflux_blackbox::Blackbox;
use huxflux_harness::Harnesses;
use huxflux_protocol::RunsIn;
use huxflux_sandbox::Tool;
use huxflux_watcher::Watcher;
use reqwest::Client;

use crate::{
    runner_credentials::Switches, runner_files::FileServer, runner_hux::Hux, runner_updates::Updates,
};

#[derive(Clone, Debug)]
pub struct Setup {
    /// For the runner's own files and the workspaces it makes.
    pub home: PathBuf,
    /// The user's own home folder.
    pub user_home: PathBuf,
    /// Folders that no agent with limits may see or get, because Huxflux keeps its data there.
    pub private: Vec<PathBuf>,
    /// The kind of sandbox that it runs in, whose limits are held from outside. So it adds none.
    pub sandbox: Option<RunsIn>,
    /// Has a folder for the login of each harness, which all sandboxes share.
    pub logins: Option<PathBuf>,
    /// What limits agents on this machine.
    pub restricted: Option<Tool>,
    /// The program of the system for the Keychain, by its full path. Only a Mac has one.
    pub keychain: Option<PathBuf>,
    /// Where the browser for agents is, if it isn't in one of the usual places.
    pub browser: huxflux_pages::Programs,
    /// What controls that browser, instead of the built-in choice.
    pub driver: Option<huxflux_pages::Driver>,
    /// The user's own, for terminals.
    pub shell: PathBuf,
    /// Folders to look for programs in, as in `PATH`.
    pub path: Vec<PathBuf>,
    pub harnesses: Harnesses,
    /// Where agents reach the hub's tools, as seen from this machine.
    pub tools_url: Option<String>,
    /// For agents that get those tools as commands.
    pub hux: Option<Hux>,
    /// For files that are sent to agents or that the user gets from them.
    pub files: Option<FileServer>,
    /// What takes credentials away from programs that are running.
    pub switches: Switches,
    /// Where an agent is, by harness name, if it isn't in `path`.
    pub programs: BTreeMap<String, PathBuf>,
    /// An agent's program is ended after this long, once nothing that it started runs. Its conversation continues later.
    pub idle: Duration,
    /// The user is told of what runs this long for an idle agent.
    pub notice: Duration,
    /// How long an agent gets to stop before its program is ended.
    pub grace: Duration,
    /// Files are read again after this long when reading failed, or when this machine can't watch them.
    pub read_again: Duration,
    /// Agents pause when about this much waits for the hub, in bytes.
    pub max_buffer: u64,
    /// Reports about earlier crashes, if nobody else tells the hub about them.
    pub blackbox: Option<Blackbox>,
    pub version: String,
    /// Gets other versions, if this program can do that.
    pub updates: Option<Arc<dyn Updates>>,
    pub watcher: Watcher,
}

impl Setup {
    pub fn new(home: PathBuf, path: Vec<PathBuf>, harnesses: Harnesses) -> Self {
        Self {
            user_home: home.parent().unwrap_or(&home).into(),
            private: vec![home.clone()],
            sandbox: None,
            logins: None,
            restricted: None,
            keychain: cfg!(target_os = "macos").then(|| "/usr/bin/security".into()),
            browser: huxflux_pages::Programs::default(),
            driver: None,
            shell: "/bin/sh".into(),
            home,
            path,
            harnesses,
            tools_url: None,
            hux: None,
            files: None,
            switches: Switches::default(),
            programs: BTreeMap::new(),
            idle: Duration::from_mins(10),
            notice: Duration::from_hours(1),
            grace: Duration::from_secs(10),
            read_again: Duration::from_secs(5),
            max_buffer: 256 * 1024 * 1024,
            blackbox: None,
            version: env!("CARGO_PKG_VERSION").into(),
            updates: None,
            watcher: Watcher::new(),
        }
    }

    /// Reaches the hub.
    pub(crate) fn http(&self) -> Client {
        self.hux.as_ref().map(|hux| hux.http.clone()).unwrap_or_default()
    }
}
