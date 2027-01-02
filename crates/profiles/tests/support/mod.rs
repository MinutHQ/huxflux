use std::time::Duration;

use huxflux_kernel::{AgentId, ProfileId, ProjectId, Result, Supervisor};
use huxflux_policy::{Caller, Scope, Subject};
use huxflux_profiles::{
    Access, CredentialContent, MIGRATIONS, NewCredential, ProfileContent, SentAs, create_profile, set_access,
};
use huxflux_protocol::{AccessLevel, Browser, Network, RunsIn};
use huxflux_store::{Replay, Store, Tx};
use rusqlite::Connection;
use tempfile::TempDir;

pub(crate) struct Hub {
    store: Store,
    _directory: TempDir,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let (store, service) = Store::open(&directory.path().join("hub.db"), MIGRATIONS).unwrap();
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

    pub(crate) async fn profile(&self, content: ProfileContent) -> ProfileId {
        self.write(move |tx| create_profile(tx, Caller::User, content)).await.unwrap()
    }

    pub(crate) async fn set(&self, scope: Scope, access: Access) {
        self.write(move |tx| set_access(tx, Caller::User, scope, Some(access))).await.unwrap();
    }

    pub(crate) async fn event_kinds(&self) -> Vec<String> {
        match self.store.events_after(0, 1000).await.unwrap() {
            Replay::Events(events) => events.into_iter().map(|event| event.kind).collect(),
            Replay::Reset => panic!("unexpected reset"),
        }
    }
}

pub(crate) fn credential(name: &str, secret: Option<&str>) -> NewCredential {
    let hosts = vec!["api.example.com".parse().unwrap()];
    let content =
        CredentialContent { name: name.into(), hosts, sent_as: SentAs::Bearer, variables: Vec::new() };
    NewCredential { content, secret: secret.map(Into::into) }
}

pub(crate) fn content(name: &str, read: &[&str], network: Network) -> ProfileContent {
    let read = read.iter().map(ToString::to_string).collect();
    ProfileContent { name: name.into(), read, network, ..ProfileContent::default() }
}

pub(crate) fn restricted(profile: Option<ProfileId>) -> Access {
    Access { runs_in: RunsIn::Machine, level: AccessLevel::Limited, profile, browser: Browser::None }
}

pub(crate) const FULL: Access =
    Access { runs_in: RunsIn::Machine, level: AccessLevel::Full, profile: None, browser: Browser::None };

pub(crate) fn someone(project: Option<ProjectId>) -> Subject {
    Subject { agent: AgentId::generate(), project }
}
