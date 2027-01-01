pub(crate) mod connect;

use std::{collections::BTreeSet, time::Duration};

use huxflux_access::{Device, KeyContent, KeyReach, MIGRATIONS, Rights, add_connection, create_pairing_code};
use huxflux_commonartifacts::Rights as Allowed;
use huxflux_kernel::{AgentId, ConnectionId, RepositoryId, Result, Supervisor};
use huxflux_policy::{Caller, Subject};
use huxflux_profiles::Access;
use huxflux_store::{Clock, Store, Tx};
use jiff::Timestamp;
use tempfile::TempDir;

pub(crate) struct Hub {
    pub(crate) store: Store,
    _directory: TempDir,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let clock = Clock::stopped_at(Timestamp::now());
    let file = directory.path().join("hub.db");
    let (store, service) = Store::open_with_clock(&file, MIGRATIONS, clock).unwrap();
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

pub(crate) fn some_rights() -> Rights {
    Rights {
        repositories: BTreeSet::from([RepositoryId::generate()]),
        machines: BTreeSet::new(),
        harnesses: BTreeSet::from(["one".into()]),
        access: Access::default(),
        workers: 2,
        tokens: 1000,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    }
}

pub(crate) fn everything() -> KeyContent {
    KeyContent { name: "Planner".into(), reach: KeyReach::Everything, can: Allowed::all() }
}

pub(crate) async fn connected(hub: &Hub) -> (ConnectionId, String) {
    hub.write(|tx| add_connection(tx, Caller::User, "planner", None, some_rights())).await.unwrap()
}
