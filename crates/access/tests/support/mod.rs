#![allow(dead_code, reason = "each test file uses its own part")]

use std::time::Duration;

use huxflux_access::{Device, MIGRATIONS, create_pairing_code};
use huxflux_kernel::{AgentId, Result, Supervisor};
use huxflux_policy::{Caller, Subject};
use huxflux_store::{Store, Tx};
use tempfile::TempDir;

pub(crate) struct Hub {
    pub(crate) store: Store,
    _directory: TempDir,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let (store, service) = Store::open(&directory.path().join("hub.db"), MIGRATIONS).unwrap();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    Hub { store, _directory: directory }
}

pub(crate) fn an_agent() -> Caller {
    Caller::Agent(Subject { agent: AgentId::generate(), project: None })
}

impl Hub {
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.store.write(work).await
    }

    pub(crate) async fn code(&self, device: Device) -> String {
        self.write(move |tx| create_pairing_code(tx, Caller::User, device)).await.unwrap().code
    }
}
