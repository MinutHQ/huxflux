use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use huxflux_agents::AgentsListener;
use huxflux_decisions::{
    Access, Answer, Decider, DeciderInfo, Deciders, NewConnection, Question, connect_decider,
};
use huxflux_kernel::RepositoryId;
use huxflux_placement::{Asked, Placed, place};
use huxflux_policy::Caller::User;
use huxflux_workspaces::add_repository;

/// Gives these probabilities, or fails without any.
#[derive(Clone, Default)]
pub(crate) struct Played {
    pub(crate) answer: Arc<Mutex<Option<Answer>>>,
    pub(crate) heard: Arc<Mutex<Vec<Question>>>,
}

#[async_trait::async_trait]
impl Decider for Played {
    fn describe(&self) -> DeciderInfo {
        DeciderInfo { id: "played", name: "Played", needs_address: false, needs_key: false }
    }

    async fn decide(&self, _: &Access, question: &Question) -> Result<Answer, String> {
        self.heard.lock().unwrap().push(question.clone());
        self.answer.lock().unwrap().clone().ok_or_else(|| "It is off.".into())
    }
}

impl Played {
    pub(crate) fn says(&self, answer: &[(&str, f64)]) {
        let answer: BTreeMap<_, _> = answer.iter().map(|(name, value)| ((*name).into(), *value)).collect();
        *self.answer.lock().unwrap() = Some(answer);
    }

    pub(crate) fn times(&self) -> usize {
        self.heard.lock().unwrap().len()
    }
}

pub(crate) struct Hub {
    pub(crate) inner: huxflux_testkit::Hub,
    pub(crate) played: Played,
    pub(crate) deciders: Deciders,
}

pub(crate) fn hub() -> Hub {
    let migrations = [
        huxflux_policy::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_decisions::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_sandboxes::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        huxflux_agents::MIGRATIONS,
        huxflux_artifacts::MIGRATIONS,
        huxflux_tasks::MIGRATIONS,
    ];
    let played = Played::default();
    Hub {
        inner: huxflux_testkit::hub_with_files(&migrations, |files| AgentsListener::new(files.clone())),
        deciders: Deciders::new(vec![Box::new(played.clone())]),
        played,
    }
}

impl Hub {
    pub(crate) async fn repository(&self, name: &'static str) -> RepositoryId {
        let url = format!("https://example.com/acme/{name}.git");
        self.inner.write(move |tx| add_repository(tx, User, name, Some(&url))).await.unwrap()
    }

    pub(crate) async fn connect(&self) {
        let deciders = self.deciders.clone();
        let new = NewConnection {
            decider: "played".into(),
            address: None,
            key: None,
            model: None,
            sure_enough: None,
        };
        self.inner.write(move |tx| connect_decider(tx, User, &deciders, new)).await.unwrap();
    }

    pub(crate) async fn place(&self, asked: Asked) -> Placed {
        place(&self.inner.store, &self.deciders, asked, true).await.unwrap()
    }
}

pub(crate) fn about(text: &str) -> Asked {
    Asked { text: text.into(), project: None, is_from_outside: false }
}
