//! Where an app begins: the hubs it is paired with.

use std::{
    fs::{File, TryLockError, create_dir_all},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_computer::Computer;
use huxflux_tunnel::{App, Identity, Link, sign_in};
use tokio::sync::watch;
use url::Url;

use crate::{
    sdk_http::client,
    sdk_hub::{Core, Hub, save_all},
    sdk_hubs::Inner,
    sdk_keys::{AtRelay, Keys, SavedHub, Vault, encode},
    sdk_pairing::{home, pair_at_home, pair_by_link},
    sdk_problem::{Problem, Result},
    sdk_sign_in::SignIn,
    sdk_timing::Timing,
    sdk_work::{Threads, blocking},
};

const TRIES: u32 = 100;
const BETWEEN_TRIES: Duration = Duration::from_millis(10);

/// Only one at a time can use the same folder. It can be dropped on any thread.
pub struct Sdk {
    inner: Arc<Inner>,
    threads: Arc<Threads>,
}

#[expect(clippy::disallowed_methods, reason = "runs on a thread for blocking work")]
fn lock(folder: &Path) -> Result<File> {
    create_dir_all(folder).map_err(Problem::storage)?;
    let lock = File::create(folder.join("lock")).map_err(Problem::storage)?;
    for _ in 0..TRIES {
        // The threads of one that was just dropped can need a moment.
        if lock.try_lock().is_ok() {
            return Ok(lock);
        }
        std::thread::sleep(BETWEEN_TRIES);
    }
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(Problem::new("already_open", "This app is running already.")),
        Err(TryLockError::Error(error)) => Err(Problem::storage(error)),
    }
}

impl Sdk {
    /// `folder` belongs to the SDK, and `name` tells the user which device this is. Connects to all hubs at once.
    pub async fn open(folder: PathBuf, name: String, keys: Arc<dyn Keys>) -> Result<Self> {
        Self::open_with(folder, name, keys, Timing::default()).await
    }

    /// For tests that can't wait.
    pub async fn open_with(
        folder: PathBuf,
        name: String,
        keys: Arc<dyn Keys>,
        timing: Timing,
    ) -> Result<Self> {
        let threads = Arc::new(Threads::start()?);
        let work = threads.work()?;
        let starting = work.clone();
        let inner = starting.run(async move {
            let at = folder.clone();
            let lock = blocking(move || lock(&at)).await?;
            let inner = Arc::new(Inner {
                work,
                vault: Vault::open(keys).await?,
                http: client(false)?,
                near: client(true)?,
                name,
                timing,
                folder,
                hubs: Mutex::default(),
                active: watch::Sender::new(true),
                lock: Mutex::new(Some(lock)),
            });
            let secrets = inner.vault.secrets().await;
            for (id, saved) in &secrets.hubs {
                inner.start(id, saved, &secrets).await?;
            }
            Ok(inner)
        });
        Ok(Self { inner: inner.await?, threads })
    }

    fn with(&self, core: Arc<Core>) -> Hub {
        Hub { core, sdk: Arc::clone(&self.inner), threads: Arc::clone(&self.threads) }
    }

    /// Whether the app runs on the computer of a machine, by what its `computer` says in `/v1/machines`. The hub itself
    /// can be somewhere else. Never true on a phone.
    pub async fn is_this_computer(&self, computer: String) -> bool {
        let look = move || Ok(Computer::this().is_some_and(|this| this.made(&computer)));
        let found = self.inner.work.run(blocking(look));
        found.await.unwrap_or(false)
    }

    pub fn hubs(&self) -> Vec<Hub> {
        let hubs = self.inner.hubs.lock().unwrap_or_else(PoisonError::into_inner);
        hubs.values().cloned().map(|core| self.with(core)).collect()
    }

    pub fn hub(&self, id: &str) -> Option<Hub> {
        let hubs = self.inner.hubs.lock().unwrap_or_else(PoisonError::into_inner);
        hubs.get(id).cloned().map(|core| self.with(core))
    }

    /// With the link from a QR code. It works from anywhere.
    pub async fn pair(&self, link: String) -> Result<Hub> {
        let inner = Arc::clone(&self.inner);
        let core = self.inner.work.finish(async move {
            let link: Link = link.parse()?;
            let identity = Identity::generate()?;
            let secrets = inner.vault.secrets().await;
            let at = AtRelay { url: link.relay.clone(), hub: link.hub.clone(), key: link.key };
            let app = App {
                http: inner.client_for(&at.url),
                relay: at.url.clone(),
                hub: at.hub.clone(),
                key: at.key,
                identity: Identity::new(&identity)?,
                session: inner.session(&at.url, &secrets),
                pass: None,
            };
            let paired = pair_by_link(&app, &link, &inner.name).await?;
            let new = SavedHub {
                token: paired.token,
                client: Some(paired.id),
                home: None,
                relay: Some(at),
                identity: encode(&identity),
                push: None,
            };
            inner.add(new).await
        });
        Ok(self.with(core.await?))
    }

    /// With a code that the user types, at an address in reach. Only with HTTPS, or on this computer.
    pub async fn pair_at_home(&self, address: String, typed: String) -> Result<Hub> {
        let inner = Arc::clone(&self.inner);
        let core = self.inner.work.finish(async move {
            let home = home(&address)?;
            let paired = pair_at_home(&inner.client_for(&home), &home, &typed, &inner.name).await?;
            inner.add(SavedHub::at_home(home, paired.token, Some(paired.id))?).await
        });
        Ok(self.with(core.await?))
    }

    /// With a token, such as the one that a hub keeps in the file `local-token` for apps on the same computer.
    pub async fn add_with_token(&self, address: String, token: String) -> Result<Hub> {
        let inner = Arc::clone(&self.inner);
        let core = self.inner.work.finish(async move {
            inner.add(SavedHub::at_home(home(&address)?, token.trim().into(), None)?).await
        });
        Ok(self.with(core.await?))
    }

    /// Forgets the hub with everything that is saved of it here, and gives up the access if the hub can be reached.
    pub async fn remove(&self, hub: &str) -> Result<()> {
        let (inner, id) = (Arc::clone(&self.inner), hub.to_owned());
        self.inner.work.finish(async move { inner.remove(&id).await }).await
    }

    /// For a relay that asks who the user is. Show what it returns, and then wait for `finish`.
    pub async fn sign_in(&self, relay: String) -> Result<SignIn> {
        let inner = Arc::clone(&self.inner);
        let started = self.inner.work.run(async move {
            let wrong = |_| Problem::new("invalid_address", "This is not the address of a relay.");
            let relay: Url = relay.parse().map_err(wrong)?;
            let started = sign_in(&inner.client_for(&relay), &relay, &inner.name).await?;
            Ok(SignIn::new(relay, started, inner))
        });
        started.await
    }

    /// Saves everything and ends all work, so that the folder can be opened again. Dropping this isn't enough while the
    /// app still has a hub, or something that came from one. Those do nothing more afterwards.
    pub async fn end(&self) {
        let inner = Arc::clone(&self.inner);
        let end = async move {
            inner.end().await;
            Ok(())
        };
        drop(self.inner.work.finish(end).await);
    }

    /// Call it when the system says so. Otherwise, it can take half a minute until a dead connection is noticed.
    pub fn network_changed(&self) {
        let hubs = self.inner.hubs.lock().unwrap_or_else(PoisonError::into_inner);
        hubs.values().for_each(|core| core.connection.try_again());
    }

    /// Whether the user sees the app. In the background it follows only what `follow_in_background`
    /// began, but still sends commands and files.
    pub fn set_active(&self, is_active: bool) {
        self.inner.active.send_replace(is_active);
        if !is_active {
            let inner = Arc::clone(&self.inner);
            self.inner.work.let_go(async move {
                let hubs: Vec<_> =
                    inner.hubs.lock().unwrap_or_else(PoisonError::into_inner).values().cloned().collect();
                for core in hubs {
                    save_all(&core.connection, &core.copies).await;
                }
            });
        }
    }
}
