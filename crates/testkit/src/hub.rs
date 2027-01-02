use std::{sync::Arc, time::Duration};

use huxflux_access::{Device, create_pairing_code};
use huxflux_files::{Files, Limits};
use huxflux_kernel::{MachineId, Result, Supervisor};
use huxflux_machines::{Listener, Live, pair_machine};
use huxflux_policy::Caller;
use huxflux_store::{Clock, Migration, Replay, Store, Tx};
use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

use crate::{Runner, new_store};

pub struct Hub {
    pub store: Store,
    pub files: Files,
    pub live: Live,
    listener: Arc<dyn Listener>,
    _directory: TempDir,
}

pub fn hub(migrations: &[&[Migration]], listener: impl Listener) -> Hub {
    hub_with_files(migrations, |_| listener)
}

/// For a listener that stores files.
pub fn hub_with_files<L: Listener>(migrations: &[&[Migration]], listener: impl FnOnce(&Files) -> L) -> Hub {
    hub_with_clock(migrations, listener, Clock::default())
}

pub fn hub_with_clock<L: Listener>(
    migrations: &[&[Migration]],
    listener: impl FnOnce(&Files) -> L,
    clock: Clock,
) -> Hub {
    let directory = TempDir::new().unwrap();
    let files = Files::open(&directory.path().join("files"), Limits::default()).unwrap();
    let (store, service) = new_store(&directory.path().join("hub.db"), &migrations.concat(), clock);
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    Hub { store, live: Live::default(), listener: Arc::new(listener(&files)), files, _directory: directory }
}

impl Hub {
    pub async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.store.write(work).await
    }

    pub async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> T {
        self.store.read(work).await.unwrap()
    }

    pub async fn pair(&self) -> MachineId {
        self.pair_with_token().await.0
    }

    pub async fn pair_with_token(&self) -> (MachineId, String) {
        let code =
            self.write(|tx| create_pairing_code(tx, Caller::User, Device::Machine)).await.unwrap().code;
        self.write(move |tx| pair_machine(tx, &code, "laptop")).await.unwrap()
    }

    pub async fn connect(&self, machine: MachineId) -> Runner {
        self.connect_with_version(machine, "test").await
    }

    pub(crate) fn listener(&self) -> Arc<dyn Listener> {
        Arc::clone(&self.listener)
    }

    pub async fn connect_with_version(&self, machine: MachineId, version: &str) -> Runner {
        Runner::connect(self, machine, version).await
    }

    /// The kinds of all events about `topic`, such as `agent:agt_…`.
    pub async fn events_about(&self, topic: &str) -> Vec<String> {
        self.news_about(topic).await.into_iter().map(|(kind, _)| kind).collect()
    }

    /// The kind and the data of each event.
    pub async fn news_about(&self, topic: &str) -> Vec<(String, Value)> {
        match self.store.events_after(0, 10_000).await.unwrap() {
            Replay::Events(events) => events
                .into_iter()
                .filter(|event| event.topic == topic)
                .map(|event| (event.kind, event.data))
                .collect(),
            Replay::Reset => panic!("unexpected reset"),
        }
    }
}
