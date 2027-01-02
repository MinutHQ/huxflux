//! The previews that are open now. Nothing of them is saved, so they are gone after a restart.

use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use huxflux_kernel::{
    Error, ErrorKind, MachineId, PreviewId, Result, WorkspaceId, hash_secret, in_ms, random,
};
use huxflux_protocol::{ConnectServer, FindServer};
use huxflux_web::Web;
use tokio::sync::Mutex as Turn;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::{
    previews_door::{COOKIE, OPEN},
    previews_listener::serve,
    previews_localhost::Localhosts,
    previews_model::{NewPreview, OpenedPreview, Preview, PreviewLink, PreviewReach},
    previews_network::{Address, listen},
    previews_proxy::Proxy,
    previews_servers::Servers,
    previews_upstream::Upstream,
};

const MOST: usize = 32;
/// Links that nobody opened, and browsers that were let in.
const MOST_KEYS: usize = 32;
/// Browsers open up to six for pages, and one for each `WebSocket`.
const CONNECTIONS: usize = 128;
const LINK_LASTS: Duration = Duration::from_mins(2);

/// Copies are the same list.
#[derive(Clone)]
pub struct Previews(Arc<Inner>);

struct Inner {
    servers: Arc<dyn Servers>,
    all: Mutex<All>,
    /// Only one is opened at a time, so that asking twice gives the same one.
    opening: Turn<()>,
    localhosts: Localhosts,
}

#[derive(Default)]
struct All {
    open: BTreeMap<PreviewId, Arc<Open>>,
    /// Ports that had a preview in the network. A page that is still open there belongs to that one.
    used: HashSet<u16>,
}

pub(crate) struct Open {
    pub(crate) preview: Preview,
    starter: String,
    pub(crate) address: Address,
    pub(crate) proxy: Proxy,
    /// Name of our cookie. Browsers send it to other ports of the same IP address too, so it has to differ.
    pub(crate) cookie: String,
    keys: Mutex<Keys>,
    pub(crate) end: CancellationToken,
    /// The app on whose device it is. Nobody else gets a connection to it.
    device: Option<String>,
    /// For connections of browsers.
    pub(crate) room: Arc<Semaphore>,
}

/// By their hash. Each belongs to the app that asked for it, and goes with it.
#[derive(Default)]
struct Keys {
    links: VecDeque<Link>,
    browsers: VecDeque<Browser>,
}

struct Link {
    key: String,
    client: String,
    expires_at_ms: i64,
}

struct Browser {
    key: String,
    client: String,
    /// Also ends with the preview.
    end: CancellationToken,
}

impl Previews {
    pub fn new(servers: Arc<dyn Servers>) -> Self {
        Self(Arc::new(Inner {
            servers,
            all: Mutex::default(),
            opening: Turn::default(),
            localhosts: Localhosts::default(),
        }))
    }

    pub(crate) fn servers(&self) -> &dyn Servers {
        &*self.0.servers
    }

    pub(crate) fn localhosts(&self) -> &Localhosts {
        &self.0.localhosts
    }

    /// `client` is the app that asks. What it opened closes for its browsers when it may not use the hub any more.
    pub async fn open(
        &self,
        web: &Web,
        client: &str,
        machine: MachineId,
        wanted: NewPreview,
    ) -> Result<OpenedPreview> {
        let NewPreview { workspace, process, port, reach, address, device_port } = wanted;
        let device = (reach == PreviewReach::Device).then(|| client.to_owned());
        let _turn = self.0.opening.lock().await;
        let found = self.0.servers.find(machine, FindServer { workspace, process, port }).await?;
        let now_ms = web.store.clock.now().as_millisecond();
        let is_same = |open: &&Arc<Open>| {
            (open.preview.workspace, open.preview.port, open.preview.reach, &open.starter, &open.device)
                == (workspace, port, reach, &found.starter, &device)
                && (device.is_none() || Some(open.address.port) == device_port)
        };
        let same = self.lock().open.values().find(is_same).cloned();
        if let Some(open) = same {
            return Ok(OpenedPreview { preview: open.preview.clone(), link: open.link(client, now_ms)? });
        }
        if self.lock().open.len() >= MOST {
            let text = "Too many previews are open. Close one first.";
            return Err(Error::new(ErrorKind::Limited, "too_many_previews", text));
        }
        let take = |port| self.lock().used.insert(port);
        let opened = listen(reach, address.as_deref(), device_port, take).await?;
        let preview = Preview {
            id: PreviewId::generate(),
            workspace,
            machine,
            name: found.name,
            port,
            reach,
            origin: opened.address.origin(),
            opened_at_ms: now_ms,
        };
        let server = ConnectServer { workspace, starter: found.starter.clone(), port };
        let upstream = Upstream::new(Arc::clone(&self.0.servers), machine, server)?;
        let open = Arc::new(Open {
            cookie: format!("{COOKIE}{:016x}", u64::from_be_bytes(random::<8>()?)),
            starter: found.starter,
            proxy: Proxy::new(upstream, opened.address.clone(), port),
            address: opened.address,
            keys: Mutex::default(),
            end: web.stop.child_token(),
            device,
            room: Arc::new(Semaphore::new(CONNECTIONS)),
            preview: preview.clone(),
        });
        let link = open.link(client, now_ms)?;
        for listener in opened.listeners {
            web.tasks.spawn(serve(listener, Arc::clone(&open), web.store.clock.clone()));
        }
        self.lock().open.insert(preview.id, open);
        Ok(OpenedPreview { preview, link })
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Preview> {
        self.lock().open.values().map(|open| open.preview.clone()).collect()
    }

    pub fn link(&self, web: &Web, client: &str, id: PreviewId) -> Result<PreviewLink> {
        let open = self.lock().open.get(&id).cloned().ok_or_else(missing)?;
        // On another device, the link would lead nowhere.
        if open.device.as_ref().is_some_and(|device| device != client) {
            return Err(missing());
        }
        open.link(client, web.store.clock.now().as_millisecond())
    }

    /// Those that this app shows on its device.
    pub(crate) fn of_device(&self, client: &str, id: PreviewId) -> Result<Arc<Open>> {
        let open = self.lock().open.get(&id).cloned();
        open.filter(|open| open.device.as_deref() == Some(client)).ok_or_else(missing)
    }

    /// An app that started anew listens at another port, and can't use what it opened before.
    pub(crate) fn replaced_by(&self, new: PreviewId) -> Vec<PreviewId> {
        let all = self.lock();
        let Some(new) = all.open.get(&new).filter(|open| open.device.is_some()) else { return vec![] };
        let what = |open: &Open| {
            (open.preview.workspace, open.preview.port, open.starter.clone(), open.device.clone())
        };
        let is_older = |open: &&Arc<Open>| open.preview.id != new.preview.id && what(open) == what(new);
        all.open.values().filter(is_older).map(|open| open.preview.id).collect()
    }

    /// `false` if it isn't open.
    pub fn close(&self, id: PreviewId) -> bool {
        let closed = self.lock().open.remove(&id);
        closed.inspect(|open| open.end.cancel()).is_some()
    }

    /// Browsers that were let in for an app that isn't in `clients` have to go.
    pub(crate) fn keep_only(&self, clients: &HashSet<String>) {
        for open in self.lock().open.values() {
            open.keep_only(clients);
        }
    }

    /// What each needs to stay open: its workspace, and the app if it is on the app's device.
    pub(crate) fn needs(&self) -> Vec<(PreviewId, WorkspaceId, Option<String>)> {
        let needs = |open: &Arc<Open>| (open.preview.id, open.preview.workspace, open.device.clone());
        self.lock().open.values().map(needs).collect()
    }

    fn lock(&self) -> MutexGuard<'_, All> {
        self.0.all.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Open {
    fn link(&self, client: &str, now_ms: i64) -> Result<PreviewLink> {
        let key = new_key()?;
        let expires_at_ms = now_ms.saturating_add(in_ms(LINK_LASTS));
        let mut keys = self.keys();
        make_room(&mut keys.links);
        keys.links.push_back(Link { key: hash_secret(&key), client: client.into(), expires_at_ms });
        Ok(PreviewLink { url: format!("{}{OPEN}?key={key}", self.address.origin()), expires_at_ms })
    }

    /// Takes the key of a link, which works only once, and returns the one for the cookie.
    pub(crate) fn let_in(&self, key: &str, now_ms: i64) -> Result<Option<String>> {
        let hash = hash_secret(key);
        let mut keys = self.keys();
        let Some(at) = keys.links.iter().position(|link| link.key == hash) else { return Ok(None) };
        let Some(link) = keys.links.remove(at).filter(|link| now_ms < link.expires_at_ms) else {
            return Ok(None);
        };
        let key = new_key()?;
        make_room(&mut keys.browsers);
        let end = self.end.child_token();
        keys.browsers.push_back(Browser { key: hash_secret(&key), client: link.client, end });
        Ok(Some(key))
    }

    /// What ends when this browser has to go. `None` if it wasn't let in.
    pub(crate) fn knows(&self, key: &str) -> Option<CancellationToken> {
        let hash = hash_secret(key);
        self.keys().browsers.iter().find(|browser| browser.key == hash).map(|browser| browser.end.clone())
    }

    fn keep_only(&self, clients: &HashSet<String>) {
        let mut keys = self.keys();
        keys.links.retain(|link| clients.contains(&link.client));
        keys.browsers.retain(|browser| {
            let stays = clients.contains(&browser.client);
            if !stays {
                browser.end.cancel();
            }
            stays
        });
    }

    fn keys(&self) -> MutexGuard<'_, Keys> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) fn missing() -> Error {
    Error::not_found("preview_not_found", "This preview is closed.")
}

fn make_room<T>(all: &mut VecDeque<T>) {
    while all.len() >= MOST_KEYS {
        all.pop_front();
    }
}

fn new_key() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}
