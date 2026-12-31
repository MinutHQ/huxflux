//! The standard that every kind of sandbox follows, whether it is a container, a microVM or a cloud service.

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, MachineId, Result, SandboxId, Token};
use huxflux_protocol::{Ability, CredentialHeader, Host, Isolation, Limits, UsedCredential};
use huxflux_store::Tx;
use rusqlite::Connection;
use tokio::{sync::watch, time::timeout};

/// How long to wait for the kinds that are added after the start.
const PATIENCE: Duration = Duration::from_secs(10);

/// The code of an error that says: everything else was done, but the files from the last run are gone.
pub const FILES_LOST: &str = "files_lost";

/// What a sandbox is to be.
#[derive(Clone, Debug)]
pub struct Blueprint {
    pub id: SandboxId,
    pub name: String,
    pub image: String,
    /// What can be reached from inside. Folders of the user are never among it.
    pub limits: Limits,
    /// Must be added outside, and never get in.
    pub credentials: Vec<(UsedCredential, CredentialHeader)>,
    /// With what its runner connects from now on. Missing if the one that it has still works.
    pub token: Option<Token>,
    /// Only for a sandbox that isn't on the hub's computer.
    pub home: Option<WayHome>,
    /// When it has to be gone, also if the hub isn't there to end it.
    pub ends_at_ms: Option<i64>,
}

/// How a runner elsewhere reaches the hub.
#[derive(Clone, Debug)]
pub struct WayHome {
    pub hub: Door,
    /// Works once, and only for this sandbox. Missing if its runner has a token already.
    pub code: Option<Token>,
}

/// Where the hub can be reached from anywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    /// What the runner is told.
    pub address: String,
    /// What has to be open for that.
    pub host: Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: SandboxId,
    pub is_running: bool,
    /// Missing if nobody keeps that.
    pub since_ms: Option<i64>,
}

/// What a kind can hold. The user hears about the rest before anything is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Abilities {
    /// `CloudSandbox` for one that isn't on the user's computer, and so costs money while it runs.
    pub isolation: Isolation,
    pub can: Vec<Ability>,
    /// The most that the service lets one run.
    pub longest_minutes: Option<u32>,
}

impl Abilities {
    /// For a kind on the hub's own computer, whose limits the hub holds.
    pub fn local() -> Self {
        Self { isolation: Isolation::LocalSandbox, can: Ability::ALL.to_vec(), longest_minutes: None }
    }

    pub(crate) fn can(&self, ability: Ability) -> bool {
        self.can.contains(&ability)
    }

    pub(crate) fn is_away(&self) -> bool {
        self.isolation == Isolation::CloudSandbox
    }
}

/// A way to make sandboxes. All of it can be repeated without harm.
#[async_trait::async_trait]
pub trait SandboxKind: Send + Sync {
    /// Never changes, because it is saved.
    fn name(&self) -> &str;

    /// For people.
    fn title(&self) -> &str;

    fn abilities(&self) -> Abilities;

    /// Why it doesn't work here, and what the user can do.
    async fn check(&self) -> std::result::Result<(), String>;

    /// Makes it run with exactly these limits. One that already runs keeps running, but gets the new limits and the new
    /// end. If this fails, nothing can be reached from inside. `FILES_LOST` is the only error after which it runs.
    async fn start(&self, blueprint: &Blueprint) -> Result<()>;

    /// Its files stay if the kind keeps them. `FILES_LOST` if it stopped and they didn't.
    async fn stop(&self, id: SandboxId) -> Result<()>;

    /// Also its files. Succeeds if there is none.
    async fn remove(&self, id: SandboxId) -> Result<()>;

    /// All that this hub made, also those that it has forgotten, and none that another hub made. Fails rather than
    /// leaving one out.
    async fn list(&self) -> Result<Vec<Found>>;
}

/// What the service needs from other parts of the hub.
#[async_trait::async_trait]
pub trait Surroundings: Send + Sync {
    /// Where the runner of this machine reaches this hub from elsewhere. Otherwise why it can't, and what the user can do.
    async fn door(&self, machine: MachineId) -> std::result::Result<Door, String>;

    /// Whether there is work on this machine that would be lost with it.
    async fn has_unsaved(&self, machine: MachineId) -> Result<bool>;

    /// Since when nobody works on this machine or uses it, in Unix milliseconds. `None` while somebody does, or if it
    /// isn't connected.
    fn quiet_since(&self, connection: &Connection, machine: MachineId) -> Result<Option<i64>>;

    /// Its files are gone, or are about to be, so its agents go on with what was saved. Those that began something at
    /// this time or later already work with what is there now.
    fn leave(&self, tx: &mut Tx<'_>, machine: MachineId, since_ms: i64) -> Result<()>;

    /// Whether a program that was started there still runs. Fails if nobody knows.
    async fn still_runs(&self, machine: MachineId) -> Result<bool>;

    /// Fails if `save_work` would, and changes nothing.
    async fn can_save(&self, machine: MachineId) -> Result<()>;

    /// Brings unsaved work on this machine to where the user finds it. Fails if any of it would be lost.
    async fn save_work(&self, machine: MachineId) -> Result<()>;

    /// Like `save_work`, but it is kept to itself until `settle_copies`.
    async fn copy_work(&self, machine: MachineId) -> Result<()>;

    /// Shows the copies to the user, or deletes them because the kind has kept the files.
    async fn settle_copies(&self, machine: MachineId, are_needed: bool) -> Result<()>;
}

/// Those that this hub knows.
#[derive(Clone, Default)]
pub struct Kinds {
    own: Arc<Vec<Arc<dyn SandboxKind>>>,
    added: Option<watch::Receiver<Vec<Arc<dyn SandboxKind>>>>,
}

impl Kinds {
    pub fn new(kinds: Vec<Arc<dyn SandboxKind>>) -> Self {
        Self { own: Arc::new(kinds), added: None }
    }

    /// More of them, which can change at any time.
    #[must_use]
    pub fn with_added(self, added: watch::Receiver<Vec<Arc<dyn SandboxKind>>>) -> Self {
        Self { added: Some(added), ..self }
    }

    pub(crate) fn all(&self) -> Vec<Arc<dyn SandboxKind>> {
        let added = self.added.as_ref().map(|added| added.borrow().clone()).unwrap_or_default();
        self.own.iter().cloned().chain(added).collect()
    }

    pub(crate) fn find(&self, name: &str) -> Result<Arc<dyn SandboxKind>> {
        let unknown =
            || Error::invalid("unknown_sandbox_kind", "This hub can't make sandboxes of this kind.");
        self.all().into_iter().find(|kind| kind.name() == name).ok_or_else(unknown)
    }

    /// Returns once those are known that are added after the start.
    pub(crate) async fn ready(&mut self) {
        if self.added.is_some() {
            timeout(PATIENCE, self.changed()).await.ok();
        }
    }

    /// Returns when there are others than at the last call.
    pub(crate) async fn changed(&mut self) {
        let changed = match &mut self.added {
            Some(added) => added.changed().await.is_ok(),
            None => false,
        };
        if !changed {
            std::future::pending::<()>().await;
        }
    }
}
