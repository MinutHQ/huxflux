//! The standard that every kind of sandbox follows, whether it is a container, a microVM or a cloud service.

use std::sync::Arc;

use huxflux_kernel::{Error, Result, SandboxId, Token};
use huxflux_protocol::{CredentialHeader, Limits, UsedCredential};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: SandboxId,
    pub is_running: bool,
}

/// A way to make sandboxes. All of it can be repeated without harm.
#[async_trait::async_trait]
pub trait SandboxKind: Send + Sync {
    /// Never changes, because it is saved.
    fn name(&self) -> &'static str;

    /// For people.
    fn title(&self) -> &'static str;

    /// Why it doesn't work here, and what the user can do.
    async fn check(&self) -> std::result::Result<(), String>;

    /// Makes it run with exactly these limits. One that already runs keeps running, but gets the new limits. If this
    /// fails, nothing can be reached from inside.
    async fn start(&self, blueprint: &Blueprint) -> Result<()>;

    /// Its files stay.
    async fn stop(&self, id: SandboxId) -> Result<()>;

    /// Also its files.
    async fn remove(&self, id: SandboxId) -> Result<()>;

    /// All that this hub made, also those that it has forgotten.
    async fn list(&self) -> Result<Vec<Found>>;
}

/// Those that this hub knows.
#[derive(Clone, Default)]
pub struct Kinds(Arc<Vec<Box<dyn SandboxKind>>>);

impl Kinds {
    pub fn new(kinds: Vec<Box<dyn SandboxKind>>) -> Self {
        Self(Arc::new(kinds))
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &dyn SandboxKind> {
        self.0.iter().map(Box::as_ref)
    }

    pub(crate) fn find(&self, name: &str) -> Result<&dyn SandboxKind> {
        let unknown =
            || Error::invalid("unknown_sandbox_kind", "This hub can't make sandboxes of this kind.");
        self.all().find(|kind| kind.name() == name).ok_or_else(unknown)
    }
}
