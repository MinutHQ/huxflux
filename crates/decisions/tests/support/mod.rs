use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_decisions::{
    Access, Answer, Choice, Connection, Decider, DeciderInfo, Deciders, MIGRATIONS, NewConnection, Question,
    connect_decider, overview,
};
use huxflux_kernel::{ApiKey, Result, Supervisor};
use huxflux_policy::Caller;
use huxflux_store::{Replay, Store};
use tempfile::TempDir;

pub(crate) const KEY: &str = "very-secret";

/// Gives this answer each time, or never answers.
#[derive(Clone, Default)]
pub(crate) struct Played {
    pub(crate) answer: Arc<Mutex<Option<Result<Answer, String>>>>,
    pub(crate) heard: Arc<Mutex<Vec<(Access, Question)>>>,
}

#[async_trait::async_trait]
impl Decider for Played {
    fn describe(&self) -> DeciderInfo {
        DeciderInfo { id: "played", name: "Played", needs_address: true, needs_key: true }
    }

    async fn decide(&self, access: &Access, question: &Question) -> Result<Answer, String> {
        self.heard.lock().unwrap().push((access.clone(), question.clone()));
        let answer = self.answer.lock().unwrap().clone();
        match answer {
            Some(answer) => answer,
            None => std::future::pending().await,
        }
    }
}

impl Played {
    pub(crate) fn says(&self, answer: &[(&str, f64)]) {
        let answer = answer.iter().map(|(name, value)| ((*name).into(), *value)).collect();
        *self.answer.lock().unwrap() = Some(Ok(answer));
    }

    pub(crate) fn fails(&self, why: &str) {
        *self.answer.lock().unwrap() = Some(Err(why.into()));
    }
}

pub(crate) struct Hub {
    pub(crate) store: Store,
    pub(crate) played: Played,
    pub(crate) deciders: Deciders,
    _directory: TempDir,
}

pub(crate) fn hub() -> Hub {
    let directory = TempDir::new().unwrap();
    let (store, service) = Store::open(&directory.path().join("hub.db"), MIGRATIONS).unwrap();
    tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(std::future::pending()));
    let played = Played::default();
    let deciders = Deciders::new(vec![Box::new(played.clone())]);
    Hub { store, played, deciders, _directory: directory }
}

impl Hub {
    pub(crate) async fn connect(&self, caller: Caller, new: NewConnection) -> Result<(), &'static str> {
        let deciders = self.deciders.clone();
        let connected = self.store.write(move |tx| connect_decider(tx, caller, &deciders, new));
        connected.await.map_err(|error| error.code())
    }

    pub(crate) async fn connection(&self) -> Option<Connection> {
        let deciders = self.deciders.clone();
        self.store.read(move |connection| overview(connection, &deciders)).await.unwrap().connection
    }

    /// What clients were told, as text.
    pub(crate) async fn events(&self) -> Vec<String> {
        match self.store.events_after(0, 1000).await.unwrap() {
            Replay::Events(events) => {
                events.iter().map(|event| format!("{} {}", event.kind, event.data)).collect()
            }
            Replay::Reset => Vec::new(),
        }
    }
}

pub(crate) fn played(key: Option<&str>) -> NewConnection {
    NewConnection {
        decider: "played".into(),
        address: "https://a.example.com".parse().ok(),
        key: key.map(|key| ApiKey::try_from(key.to_owned()).unwrap()),
        model: None,
        sure_enough: None,
    }
}

pub(crate) fn question() -> Question {
    let option = |name: &str| Choice { name: name.into(), description: None };
    Question { text: "Fix it".into(), question: "Which?".into(), options: vec![option("web"), option("api")] }
}
