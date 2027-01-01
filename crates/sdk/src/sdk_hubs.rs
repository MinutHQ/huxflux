//! The hubs of an app, and what each of them needs to stay connected.

use std::{
    collections::BTreeMap,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_kernel::is_this_computer;
use huxflux_tunnel::{Identity, Session};
use hyper::Method;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::{sync::watch, time::sleep};
use tokio_util::task::AbortOnDropHandle;
use url::Url;

use crate::{
    sdk_connection::Connection,
    sdk_copies::Sealed,
    sdk_drafts::Drafts,
    sdk_hub::{Core, save_all},
    sdk_keys::{AtRelay, PushKeys, SavedHub, Secrets, Vault, decode, encode, random},
    sdk_outbox::Outbox,
    sdk_problem::{Problem, Result},
    sdk_state::HubState,
    sdk_timing::Timing,
    sdk_ways::{Ask, Ways},
    sdk_work::Work,
};

/// A hub that is away can't be told that it is removed. The user can still remove the app there.
const TO_SAY_GOODBYE: Duration = Duration::from_secs(5);

pub(crate) struct Inner {
    pub(crate) work: Work,
    pub(crate) vault: Vault,
    pub(crate) http: Client,
    /// For this computer, where no proxy can help.
    pub(crate) near: Client,
    /// How the hub and the relay call this device.
    pub(crate) name: String,
    pub(crate) timing: Timing,
    pub(crate) folder: PathBuf,
    pub(crate) hubs: Mutex<BTreeMap<String, Arc<Core>>>,
    pub(crate) active: watch::Sender<bool>,
    /// Kept locked while this is open.
    pub(crate) lock: Mutex<Option<File>>,
}

impl SavedHub {
    pub(crate) fn at_home(home: Url, token: String, client: Option<String>) -> Result<Self> {
        let identity = encode(&Identity::generate()?);
        Ok(Self { token, client, home: Some(home), relay: None, identity, push: None })
    }

    /// Pairing with the same hub again keeps its local copy and its commands.
    fn is_same_as(&self, other: &Self) -> bool {
        (self.home.is_some() && self.home == other.home)
            || (self.relay.is_some() && self.relay == other.relay)
    }
}

fn ended() -> Problem {
    Problem::new("closed", "The app has closed this.")
}

impl Inner {
    pub(crate) fn client_for(&self, url: &Url) -> Client {
        if is_this_computer(url) { self.near.clone() } else { self.http.clone() }
    }

    pub(crate) fn session(&self, relay: &Url, secrets: &Secrets) -> Option<Session> {
        let refresh = secrets.relays.get(relay)?;
        Some(Session::new(self.client_for(relay), relay.clone(), refresh.clone()))
    }

    /// Fails after `end`.
    fn check_open(&self) -> Result<()> {
        let lock = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        lock.as_ref().map(drop).ok_or_else(ended)
    }

    /// Saves everything and lets another one use the folder, even if the app still has parts of this.
    pub(crate) async fn end(&self) {
        loop {
            let next = self.hubs.lock().unwrap_or_else(PoisonError::into_inner).pop_first();
            let Some((_, core)) = next else { break };
            save_all(&core.connection, &core.copies).await;
            core.drafts.save().await;
            core.end(HubState::Connecting { problem: Some(ended()) }).await;
        }
        drop(self.lock.lock().unwrap_or_else(PoisonError::into_inner).take());
    }

    pub(crate) async fn add(self: &Arc<Self>, mut new: SavedHub) -> Result<Arc<Core>> {
        self.check_open()?;
        let fresh = encode(&random::<9>()?);
        let (id, saved) = self
            .vault
            .change(|secrets| {
                let same = secrets.hubs.iter().find(|(_, known)| known.is_same_as(&new));
                let id = same.map_or(fresh, |(id, _)| id.clone());
                if let Some(known) = secrets.hubs.get(&id) {
                    new.push.clone_from(&known.push);
                    new.home = new.home.take().or_else(|| known.home.clone());
                }
                secrets.hubs.insert(id.clone(), new.clone());
                (id, new)
            })
            .await?;
        let secrets = self.vault.secrets().await;
        self.start(&id, &saved, &secrets).await
    }

    /// Replaces one that runs with the same ID.
    pub(crate) async fn start(
        self: &Arc<Self>,
        id: &str,
        saved: &SavedHub,
        secrets: &Secrets,
    ) -> Result<Arc<Core>> {
        let before = self.hubs.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
        if let Some(before) = before {
            before.end(HubState::NotPaired).await;
        }
        let (key, place) = (decode(&secrets.disk)?, self.place(id));
        let copies = Sealed::new(place.join("copies"), &key)?;
        let state = watch::Sender::new(HubState::Connecting { problem: None });
        let home = saved.home.clone().map(|url| (self.client_for(&url), url));
        let identity = Identity::new(&decode(&saved.identity)?)?;
        let ways = Ways::new(home, saved.token.clone().into(), identity, state.clone(), self.timing)?;
        let ways = Arc::new(ways);
        if let Some(relay) = &saved.relay {
            let session = self.session(&relay.url, secrets);
            ways.set_relay(self.client_for(&relay.url), relay.clone(), session).await?;
        }
        let connection = Arc::new(Connection::new(Arc::clone(&ways), self.active.clone(), self.timing));
        let commands = Sealed::new(place.join("commands"), &key)?;
        let outbox = Outbox::open(commands, Arc::clone(&ways), self.work.clone(), self.timing).await;
        let edits = Sealed::new(place.join("edits"), &key)?;
        let drafts = Drafts::open(edits, Arc::clone(&ways), self.timing).await;
        let mut tasks = self.tasks(id, &connection, &copies);
        tasks.push(drafts.start(&self.work));
        let (id, tasks) = (id.to_owned(), Mutex::new(tasks));
        let core = Core { id: id.clone(), ways, connection, outbox, drafts, copies, state, tasks };
        let core = Arc::new(core);
        self.hubs.lock().unwrap_or_else(PoisonError::into_inner).insert(id, Arc::clone(&core));
        if let Err(problem) = self.check_open() {
            self.end().await;
            return Err(problem);
        }
        Ok(core)
    }

    fn place(&self, hub: &str) -> PathBuf {
        self.folder.join("hubs").join(hub)
    }

    pub(crate) async fn remove(&self, id: &str) -> Result<()> {
        let removed = self.vault.change(|secrets| secrets.hubs.remove(id)).await?;
        let core = self.hubs.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
        if let (Some(core), Some(saved)) = (&core, &removed) {
            let goodbye = async {
                if let Some(endpoint) = saved.push.as_ref().and_then(|push| push.endpoint.as_ref()) {
                    drop(self.http.delete(endpoint).send().await);
                }
                if let Some(client) = &saved.client {
                    let path = format!("/v1/clients/{client}");
                    drop(core.ways.ask(Ask::json(Method::DELETE, path, &Value::Null)).await);
                }
            };
            drop(tokio::time::timeout(TO_SAY_GOODBYE, goodbye).await);
        }
        if let Some(core) = core {
            core.end(HubState::NotPaired).await;
        }
        let place = self.place(id);
        match tokio::fs::remove_dir_all(place).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Problem::storage(error)),
            _ => Ok(()),
        }
    }

    pub(crate) async fn signed_in(&self, relay: Url, refresh: String) -> Result<()> {
        self.vault.change(|secrets| secrets.relays.insert(relay.clone(), refresh)).await?;
        let secrets = self.vault.secrets().await;
        let hubs: Vec<_> =
            self.hubs.lock().unwrap_or_else(PoisonError::into_inner).values().cloned().collect();
        for core in hubs {
            if let Some(at) = core.ways.relay().await.filter(|at| at.url == relay) {
                let session = self.session(&relay, &secrets);
                core.ways.set_relay(self.client_for(&relay), at, session).await?;
                core.connection.try_again();
            }
        }
        Ok(())
    }

    /// Makes them the first time.
    pub(crate) async fn push_keys(&self, hub: &str) -> Result<PushKeys> {
        let known = self.vault.secrets().await.hubs.remove(hub).and_then(|saved| saved.push);
        if let Some(keys) = known {
            return Ok(keys);
        }
        let keys = PushKeys::generate()?;
        let made = self.vault.change(|secrets| {
            let saved = secrets.hubs.get_mut(hub)?;
            Some(saved.push.get_or_insert(keys).clone())
        });
        made.await?.ok_or_else(|| Problem::new("closed", "This hub was removed."))
    }

    fn tasks(
        self: &Arc<Self>,
        id: &str,
        connection: &Arc<Connection>,
        copies: &Sealed,
    ) -> Vec<AbortOnDropHandle<()>> {
        let (learned, news) = watch::channel(None::<AtRelay>);
        let (kept, told) = (Arc::clone(connection), Arc::clone(connection));
        let connecting = self.work.keep(
            move || {
                let (kept, learned) = (Arc::clone(&kept), learned.clone());
                async move { kept.keep(|greeting| drop(learned.send_replace(greeting.at_relay()))).await }
            },
            move |problem| told.ways.close(HubState::Connecting { problem: Some(problem) }),
        );
        let (kept, copies, save) = (Arc::clone(connection), copies.clone(), self.timing.save);
        let saving = self.work.start(async move {
            copies.tidy().await;
            loop {
                sleep(save).await;
                save_all(&kept, &copies).await;
            }
        });
        let (sdk, id, ways) = (Arc::downgrade(self), id.to_owned(), Arc::clone(&connection.ways));
        let learning = self.work.start(async move {
            let mut news = news;
            while news.changed().await.is_ok() {
                let (at, Some(sdk)) = (news.borrow_and_update().clone(), sdk.upgrade()) else { return };
                let Some(at) = at else { continue };
                if let Err(problem) = sdk.learn(&id, &ways, at).await {
                    tracing::warn!("the hub can't be used from elsewhere yet: {problem}");
                }
            }
        });
        vec![connecting, saving, learning]
    }

    /// An app that was paired at home can also use the hub's relay, once the hub knows its key.
    async fn learn(&self, id: &str, ways: &Ways, at: AtRelay) -> Result<()> {
        if ways.relay().await.as_ref() == Some(&at) {
            return Ok(());
        }
        let key = json!({ "key": ways.identity().public() });
        ways.ask(Ask::json(Method::POST, "/v1/remote/key", &key)).await?;
        let learned = at.clone();
        self.vault
            .change(|secrets| {
                if let Some(saved) = secrets.hubs.get_mut(id) {
                    saved.relay = Some(learned);
                }
            })
            .await?;
        let session = self.session(&at.url, &self.vault.secrets().await);
        ways.set_relay(self.client_for(&at.url), at, session).await
    }
}
