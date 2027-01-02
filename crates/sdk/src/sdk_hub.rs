//! Everything an app can do with one hub.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use huxflux_kernel::{FileHash, is_protected};
use huxflux_viewer::{LocalName, Shown, Wanted};
use hyper::Method;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Mutex as Turn, watch};
use tokio_util::task::AbortOnDropHandle;
use url::Url;

use crate::{
    sdk_connection::Connection,
    sdk_contents::Update,
    sdk_copies::Sealed,
    sdk_drafts::{Drafts, UnsentEdit},
    sdk_files::{Carrier, Transfer},
    sdk_following::Followed,
    sdk_hubs::Inner,
    sdk_outbox::{Command, Outbox},
    sdk_problem::{Problem, Result},
    sdk_push::Phone,
    sdk_request::Request,
    sdk_send_now::send_now,
    sdk_state::HubState,
    sdk_ways::{Ask, Ways},
    sdk_work::{Threads, Work},
};

/// The parts that go on while the app has it open.
pub(crate) struct Core {
    pub(crate) id: String,
    pub(crate) ways: Arc<Ways>,
    pub(crate) connection: Arc<Connection>,
    pub(crate) outbox: Arc<Outbox>,
    pub(crate) drafts: Arc<Drafts>,
    pub(crate) copies: Sealed,
    pub(crate) state: watch::Sender<HubState>,
    pub(crate) tasks: Mutex<Vec<AbortOnDropHandle<()>>>,
}

impl Core {
    /// An app can still have it. It does nothing more then.
    pub(crate) async fn end(&self, state: HubState) {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.ways.end(state);
        self.outbox.end().await;
        self.drafts.end().await;
        self.copies.end().await;
    }
}

/// One hub that this app is paired with. It stays connected by itself. Copies of it are the same hub.
#[derive(Clone)]
pub struct Hub {
    pub(crate) core: Arc<Core>,
    pub(crate) sdk: Arc<Inner>,
    pub(crate) threads: Arc<Threads>,
}

/// Data that is kept up to date until this is dropped.
pub struct Following {
    followed: Arc<Followed>,
    hub: Hub,
    turn: Turn<()>,
    _loading: AbortOnDropHandle<()>,
}

/// A server of an agent, shown on this device. Dropping it ends it here.
pub struct Preview {
    /// Where its pages are.
    pub origin: String,
    /// Lets one browser in.
    pub link: String,
    shown: Arc<Shown>,
    work: Work,
    _threads: Arc<Threads>,
}

#[derive(Deserialize)]
struct Notifications {
    data: Overview,
}

#[derive(Deserialize)]
struct Overview {
    ways: Vec<WayInfo>,
}

#[derive(Deserialize)]
struct WayInfo {
    name: String,
    public_key: Option<String>,
}

#[derive(Deserialize)]
struct Registered {
    endpoint: String,
}

impl Hub {
    /// What the app calls it. Another one after it was paired anew with another hub.
    pub fn id(&self) -> &str {
        &self.core.id
    }

    pub fn state(&self) -> HubState {
        self.core.state.borrow().clone()
    }

    /// Waits until the state is another one than `known`, and returns it.
    pub async fn next_state(&self, known: HubState) -> Result<HubState> {
        let mut state = self.core.state.subscribe();
        self.work()
            .run(async move {
                let next = state.wait_for(|state| *state != known).await;
                next.map(|state| state.clone()).map_err(|_| Problem::new("closed", "This hub was removed."))
            })
            .await
    }

    fn work(&self) -> &Work {
        &self.sdk.work
    }

    /// Asks once, for what isn't shown all the time. `path` is as in the API, such as `/v1/search?text=map`.
    pub async fn get(&self, path: String) -> Result<String> {
        let ways = Arc::clone(&self.core.ways);
        let answer = async move { Ok(ways.ask(Ask::get(path)).await?) };
        Ok(String::from_utf8_lossy(&self.work().run(answer).await?).into_owned())
    }

    /// Asks for `path` and keeps the answer up to date. Without a connection, it begins with the copy on this device.
    ///
    /// `topics` are of the events that can change it, such as `agent` or only `agent.moved`. A chat needs none.
    pub fn follow(&self, path: String, topics: Vec<String>) -> Following {
        self.start_to_follow(path, topics, false)
    }

    /// The same, but it goes on after `set_active(false)`. Only for the little that the user should hear of without a
    /// window, such as `/v1/needs-you`, and where the system lets the app run.
    pub fn follow_in_background(&self, path: String, topics: Vec<String>) -> Following {
        self.start_to_follow(path, topics, true)
    }

    fn start_to_follow(&self, path: String, topics: Vec<String>, in_background: bool) -> Following {
        let followed = Arc::new(Followed::new(Request::new(path, topics), in_background, self.sdk.timing));
        self.core.connection.follow(&followed);
        let (ways, copies) = (Arc::clone(&self.core.ways), self.core.copies.clone());
        let (kept, outdated) = (Arc::clone(&followed), Arc::downgrade(&followed));
        let loading = self.work().keep(
            move || {
                let (kept, ways, copies) = (Arc::clone(&kept), Arc::clone(&ways), copies.clone());
                async move { kept.keep(&ways, &copies).await }
            },
            move |_| {
                if let Some(followed) = outdated.upgrade() {
                    followed.outdate();
                }
            },
        );
        Following { followed, hub: self.clone(), turn: Turn::default(), _loading: loading }
    }

    /// Workspaces whose changed files the app shows now. The hub then keeps them up to date.
    pub fn show(&self, workspaces: Vec<String>) {
        self.core.connection.show(BTreeSet::from_iter(workspaces));
    }

    /// Agents whose chats the user has in front of them now. No device is notified about them, also not later. Call it
    /// with nothing when the window is in the background, or when nobody has used the device for some minutes.
    pub fn looking_at(&self, agents: Vec<String>) {
        self.core.connection.looking_at(BTreeSet::from_iter(agents));
    }

    /// Sends something that changes data. It is carried out once, whatever happens to the connection or the app.
    ///
    /// Returns its key as soon as it is saved on this device. Commands with the same path stay in order.
    pub async fn send(&self, method: String, path: String, body: Option<String>) -> Result<String> {
        let outbox = Arc::clone(&self.core.outbox);
        self.work().finish(async move { outbox.send(&method, path, body).await }).await
    }

    /// Sends something secret, such as the answer to `/v1/secret-requests`, and returns the hub's answer. Nothing of it
    /// is saved on this device. Without a connection it fails at once, and it isn't sent later.
    pub async fn send_unsaved(&self, method: String, path: String, body: Option<String>) -> Result<String> {
        let (ways, timing) = (Arc::clone(&self.core.ways), self.sdk.timing);
        self.work().finish(async move { send_now(&ways, timing, &method, path, body).await }).await
    }

    /// Waits for the hub's answer to a command. An error is final: it wasn't carried out, or nobody knows
    /// (`outcome_unknown`).
    pub async fn outcome(&self, key: String) -> Result<String> {
        let outbox = Arc::clone(&self.core.outbox);
        self.work().run(async move { outbox.outcome(&key).await }).await
    }

    /// Those that wait to be sent, and those that failed until `forget`. Also from before the app was started.
    pub fn commands(&self) -> Vec<Command> {
        self.core.outbox.commands()
    }

    /// Takes a command off the list. One that is on its way can still be carried out.
    pub async fn forget(&self, key: String) -> Result<()> {
        let outbox = Arc::clone(&self.core.outbox);
        self.work()
            .finish(async move {
                outbox.forget(&key).await;
                Ok(())
            })
            .await
    }

    /// What the user wrote in artifacts and the hub doesn't have yet. It is sent without an editor too, and after a
    /// restart of the app. What can't be sent has a problem, and stays until `forget_edit`.
    pub fn unsent_edits(&self) -> Vec<UnsentEdit> {
        self.core.drafts.all()
    }

    pub async fn forget_edit(&self, key: String) -> Result<()> {
        let drafts = Arc::clone(&self.core.drafts);
        self.work()
            .finish(async move {
                drafts.forget(&key).await;
                Ok(())
            })
            .await
    }

    fn carrier(&self) -> Carrier {
        Carrier {
            ways: Arc::clone(&self.core.ways),
            work: self.work().clone(),
            threads: Arc::clone(&self.threads),
            timing: self.sdk.timing,
        }
    }

    /// Sends a file of this device. The same file goes on where it was, also after a restart of the app.
    pub fn upload(&self, file: PathBuf) -> Transfer {
        self.carrier().upload(file)
    }

    /// Saves the file with this SHA-256 at `to`, once it is complete and right.
    pub fn download(&self, hash: &str, to: PathBuf) -> Result<Transfer> {
        let hash: FileHash =
            hash.parse().map_err(|error| Problem::new("invalid_hash", format!("{error}")))?;
        Ok(self.carrier().download(hash, to))
    }

    /// Opens a server from `/v1/processes` on this device, through the relay. `by_address` is for web views that don't
    /// know names under `.localhost`. Each preview then needs a web view that shares nothing.
    pub async fn preview(
        &self,
        workspace: String,
        process: String,
        port: u16,
        by_address: bool,
    ) -> Result<Preview> {
        let ways = Arc::clone(&self.core.ways);
        let (origin, link, shown) = self
            .work()
            .run(async move {
                let distant = ways.distant().await;
                let distant = distant
                    .ok_or_else(|| Problem::new("no_relay", "This hub isn't connected to a relay."))?;
                let workspace =
                    workspace.parse().map_err(|error| Problem::new("invalid_id", format!("{error}")))?;
                let name = if by_address { LocalName::Ip } else { LocalName::Own };
                let (shown, link) = distant.show(Wanted { workspace, process, port, name }).await?;
                Ok((shown.origin.clone(), link, Arc::new(shown)))
            })
            .await?;
        Ok(Preview { origin, link, shown, work: self.work().clone(), _threads: Arc::clone(&self.threads) })
    }

    /// Lets the hub send notifications to this phone. Do it at each start, because the token can change.
    pub async fn register_phone(&self, phone: Phone) -> Result<()> {
        let (sdk, id) = (Arc::clone(&self.sdk), self.core.id.clone());
        let ways = Arc::clone(&self.core.ways);
        self.work()
            .run(async move {
                let answer = ways.ask(Ask::get("/v1/notifications")).await?;
                let known: Notifications = serde_json::from_slice(&answer).map_err(Problem::internal)?;
                let push = known.data.ways.into_iter().find(|way| way.name == "web_push");
                let hub_key = push.and_then(|way| way.public_key);
                let hub_key =
                    hub_key.ok_or_else(|| Problem::new("no_web_push", "This hub sends no notifications."))?;
                let keys = sdk.push_keys(&id).await?;
                let endpoint = register(&sdk, &phone, &hub_key).await?;
                sdk.vault
                    .change(|secrets| {
                        if let Some(push) = secrets.hubs.get_mut(&id).and_then(|hub| hub.push.as_mut()) {
                            push.endpoint = Some(endpoint.clone());
                        }
                    })
                    .await?;
                let address = json!({
                    "endpoint": endpoint,
                    "keys": { "p256dh": keys.public()?, "auth": keys.auth },
                });
                let device = json!({
                    "name": sdk.name, "way": "web_push", "address": address, "can_take_back": true,
                });
                ways.ask(Ask::json(Method::POST, "/v1/notifications/devices", &device)).await?;
                Ok(())
            })
            .await
    }
}

async fn register(sdk: &Inner, phone: &Phone, hub_key: &str) -> Result<String> {
    let new = json!({
        "platform": phone.platform, "app": phone.app, "token": phone.token, "sandbox": phone.sandbox,
        "hub_key": hub_key,
    });
    let wrong = || Problem::new("invalid_address", "This is not the address of a push service.");
    let service: Url = phone.service.parse().map_err(|_| wrong())?;
    if !is_protected(&service) {
        return Err(wrong());
    }
    let url = format!("{}/v1/phones", service.as_str().trim_end_matches('/'));
    let sent = sdk.client_for(&service).post(url).timeout(sdk.timing.answer).json(&new).send().await;
    let failed = |_| Problem::new("push_unavailable", "The push service can't be reached. Try again later.");
    let answer = sent.and_then(reqwest::Response::error_for_status).map_err(failed)?;
    Ok(answer.json::<Registered>().await.map_err(failed)?.endpoint)
}

impl Following {
    /// Waits for the next update. Updates that come fast are combined, so an app gets about 30 each second at most.
    pub async fn next(&self) -> Result<Update> {
        let _turn = self.turn.lock().await;
        loop {
            // It stays ready if the app stops waiting in this moment.
            if let Some(update) = self.followed.take() {
                return Ok(update);
            }
            let followed = Arc::clone(&self.followed);
            self.hub
                .work()
                .run(async move {
                    followed.prepare().await;
                    Ok(())
                })
                .await?;
        }
    }

    /// Adds 50 older entries of a chat, which then come as an update. Returns whether there can be more.
    pub async fn load_older(&self) -> Result<bool> {
        let (followed, ways) = (Arc::clone(&self.followed), Arc::clone(&self.hub.core.ways));
        self.hub.work().run(async move { followed.load_older(&ways).await }).await
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let (followed, core) = (Arc::clone(&self.followed), Arc::clone(&self.hub.core));
        self.hub.work().let_go(async move {
            followed.save(&core.copies).await;
            drop(followed);
            core.connection.unfollow();
        });
    }
}

impl Preview {
    /// Lets one more browser in, for two minutes and once.
    pub async fn another_link(&self) -> Result<String> {
        let shown = Arc::clone(&self.shown);
        self.work.run(async move { Ok(shown.link().await?) }).await
    }
}

/// Saves what changed, now and then.
pub(crate) async fn save_all(connection: &Connection, copies: &Sealed) {
    for followed in connection.followed() {
        followed.save(copies).await;
    }
}
