use std::time::Duration;

use huxflux_kernel::{AgentId, Result, Supervisor};
pub(crate) use huxflux_policy::Caller::User;
use huxflux_policy::{Caller, Subject};
use huxflux_remote::Remote;
use huxflux_store::{Store, Tx};
use huxflux_tunnel::{Identity, PublicKey};
use rusqlite::Connection;
use tempfile::TempDir;

pub(crate) const RELAY: &str = "https://relay.example/";

pub(crate) struct Hub {
    store: Store,
    _directory: TempDir,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let migrations = [huxflux_access::MIGRATIONS, huxflux_remote::MIGRATIONS].concat();
    let (store, service) = Store::open(&directory.path().join("hub.db"), &migrations).unwrap();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    Hub { store, _directory: directory }
}

impl Hub {
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.store.write(work).await
    }

    pub(crate) async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> T {
        self.store.read(work).await.unwrap()
    }
}

pub(crate) fn new_remote() -> Remote {
    Remote::new(huxflux_testkit::identity(), std::sync::Arc::default())
}

pub(crate) fn key() -> PublicKey {
    Identity::new(&Identity::generate().unwrap()).unwrap().public()
}

pub(crate) fn agent() -> Caller {
    Caller::Agent(Subject { agent: AgentId::generate(), project: None })
}
