use std::{collections::BTreeSet, time::Duration};

use huxflux_access::{
    Device, KeyContent, KeyReach, MIGRATIONS, NewBot, Person, Rights, Writers, add_bot, add_link,
    create_pairing_code,
};
use huxflux_commonartifacts::Rights as Allowed;
use huxflux_kernel::{AgentId, ConnectionId, LinkId, RepositoryId, Result, Supervisor};
use huxflux_policy::{Caller, Subject};
use huxflux_profiles::Access;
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

pub(crate) fn person(id: &str) -> Person {
    Person { id: id.into(), name: format!("Name of {id}") }
}

pub(crate) fn a_bot(code: &str, writers: Writers) -> NewBot {
    let (name, description) = ("Helper".into(), "Looks after mail".into());
    NewBot { code: code.into(), name, description, picture: None, writers }
}

/// A link of the user "me" with one bot, and the bot's key.
pub(crate) async fn linked(hub: &Hub, writers: Writers) -> (LinkId, ConnectionId, String) {
    let made = hub.write(move |tx| {
        let link = add_link(tx, Caller::User, "Northwind", person("me"))?;
        let (bot, key) = add_bot(tx, Caller::User, link, a_bot("one", writers), some_rights())?;
        Ok((link, bot, key))
    });
    made.await.unwrap()
}
