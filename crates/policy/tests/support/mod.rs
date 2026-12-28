#![allow(dead_code, reason = "each test file uses its own part")]

use std::time::Duration;

use huxflux_kernel::{AgentId, EntryId, ProjectId, Result, Supervisor};
use huxflux_policy::{
    Action, Attempt, Author, Caller, Decision, Evidence, Grant, Level, MIGRATIONS, Scope, Subject, Terms,
    authorize, record_grant, set_level,
};
use huxflux_protocol::Event;
use huxflux_store::{Replay, Store, Tx};
use jiff::Timestamp;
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

impl Hub {
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.store.write(work).await
    }

    pub(crate) async fn set(&self, caller: Caller, scope: Scope, action: Action, level: Level) -> Result<()> {
        self.write(move |tx| set_level(tx, caller, scope, action, Some(level))).await
    }

    pub(crate) async fn attempt(&self, subject: Subject, action: Action, target: &str) -> Decision {
        self.attempt_with(subject, action, target, &[]).await
    }

    pub(crate) async fn attempt_with(
        &self,
        subject: Subject,
        action: Action,
        target: &str,
        gates: &[&str],
    ) -> Decision {
        let attempt = Attempt {
            action,
            target: target.into(),
            summary: format!("Do {target}"),
            passed_gates: gates.iter().map(ToString::to_string).collect(),
        };
        self.write(move |tx| authorize(tx, Caller::Agent(subject), attempt)).await.unwrap()
    }

    pub(crate) async fn grant(&self, subject: Subject, terms: Terms, evidence: Evidence) -> Result<Grant> {
        self.write(move |tx| record_grant(tx, subject, Action::MergeMain, terms, &evidence)).await
    }

    pub(crate) async fn events(&self) -> Vec<Event> {
        match self.store.events_after(0, 1000).await.unwrap() {
            Replay::Events(events) => events,
            Replay::Reset => panic!("unexpected reset"),
        }
    }

    pub(crate) async fn event_kinds(&self) -> Vec<String> {
        self.events().await.into_iter().map(|event| event.kind).collect()
    }
}

pub(crate) fn alone() -> Subject {
    Subject { agent: AgentId::generate(), project: None }
}

pub(crate) fn in_project() -> Subject {
    Subject { agent: AgentId::generate(), project: Some(ProjectId::generate()) }
}

pub(crate) fn lasting() -> Terms {
    Terms { gates: vec![], once: false, expires_at_ms: None }
}

pub(crate) fn once() -> Terms {
    Terms { once: true, ..lasting() }
}

/// A message from the user that is newer than anything the test did before.
pub(crate) fn said_to(subject: Subject) -> Evidence {
    said_at(subject, Timestamp::now() + Duration::from_secs(60))
}

/// A message from the user that is older than everything in the test.
pub(crate) fn said_earlier(subject: Subject) -> Evidence {
    said_at(subject, Timestamp::now() - Duration::from_secs(60))
}

fn said_at(subject: Subject, sent_at: Timestamp) -> Evidence {
    Evidence { message: EntryId::generate(), author: Author::User, sent_to: subject, sent_at }
}
