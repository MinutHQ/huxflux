use std::{sync::Arc, time::Duration};

use huxflux_access::{Device, create_pairing_code};
use huxflux_kernel::{MachineId, Result, Supervisor};
use huxflux_machines::{Listener, pair_machine};
use huxflux_policy::Caller;
use huxflux_store::{Migration, Replay, Store, Tx};
use rusqlite::Connection;
use tempfile::TempDir;

use crate::Runner;

pub struct Hub {
    pub store: Store,
    listener: Arc<dyn Listener>,
    _directory: TempDir,
}

pub fn hub(migrations: &[&[Migration]], listener: impl Listener) -> Hub {
    let directory = TempDir::new().unwrap();
    let (store, service) = Store::open(&directory.path().join("hub.db"), &migrations.concat()).unwrap();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    Hub { store, listener: Arc::new(listener), _directory: directory }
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
        let code =
            self.write(|tx| create_pairing_code(tx, Caller::User, Device::Machine)).await.unwrap().code;
        self.write(move |tx| pair_machine(tx, &code, "laptop")).await.unwrap().0
    }

    pub async fn connect(&self, machine: MachineId) -> Runner {
        Runner::connect(self.store.clone(), self.listener(), machine).await
    }

    pub(crate) fn listener(&self) -> Arc<dyn Listener> {
        Arc::clone(&self.listener)
    }

    /// The kinds of all events about `topic`, such as `agent:agt_…`.
    pub async fn events_about(&self, topic: &str) -> Vec<String> {
        match self.store.events_after(0, 10_000).await.unwrap() {
            Replay::Events(events) => {
                events.into_iter().filter(|event| event.topic == topic).map(|event| event.kind).collect()
            }
            Replay::Reset => panic!("unexpected reset"),
        }
    }
}
