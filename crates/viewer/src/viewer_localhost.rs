//! Ports of a workspace at the same ports of this device, so that `localhost` means the same on both.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use futures_util::StreamExt;
use huxflux_kernel::{Error, Result, WorkspaceId};
use tokio::{
    net::TcpListener,
    select,
    sync::{Semaphore, mpsc, watch},
    time::{Instant, sleep, timeout},
};
use tokio_util::{
    sync::{CancellationToken, DropGuard},
    task::AbortOnDropHandle,
};

use crate::{
    viewer_carry::PAUSE,
    viewer_localhost_model::{Chosen, LocalPort, LocalhostState, LocalhostStatus, News, OpenPort, PortState},
    viewer_localhost_news::Reader,
    viewer_localhost_ports::{is_here, listen},
    viewer_localhost_way::{Local, Refusal, SILENCE, Told, Way, content},
};

/// An agent can open as many as it likes, and shouldn't fill this device with them.
const MOST_PORTS: usize = 32;
/// The hub allows a hundred.
const CONNECTIONS: usize = 96;
const SHORTEST_BREAK: Duration = Duration::from_millis(500);
const LONGEST_BREAK: Duration = Duration::from_secs(10);
/// How long ports stay while the hub can't be reached. An app without access can't find out more than that.
const KEPT: Duration = Duration::from_mins(1);

/// Until this is dropped. Any program and any website on this device can reach the ports, as with a server that runs here.
pub struct Localhost {
    state: watch::Receiver<LocalhostState>,
    orders: mpsc::Sender<Order>,
    _keeping: AbortOnDropHandle<()>,
}

enum Order {
    Choose(Chosen),
    Put { port: u16, at: u16 },
}

/// Call it only when the user asks for it, never because an agent does.
pub fn localhost(way: Arc<dyn Way>, workspace: WorkspaceId, chosen: Chosen) -> Localhost {
    let first = LocalhostState { status: LocalhostStatus::Connecting, ports: Vec::new() };
    let (state, seen) = watch::channel(first);
    let (orders, received) = mpsc::channel(16);
    let all = CancellationToken::new();
    let keeper = Keeper {
        way,
        chosen,
        state,
        orders: received,
        status: LocalhostStatus::Connecting,
        moved: BTreeMap::new(),
        known: Vec::new(),
        is_here: false,
        open: BTreeMap::new(),
        refused: BTreeMap::new(),
        id: watch::Sender::new(None),
        room: Arc::new(Semaphore::new(CONNECTIONS)),
        _end: all.clone().drop_guard(),
        all,
    };
    let keeping = AbortOnDropHandle::new(tokio::spawn(keeper.keep(workspace.to_string())));
    Localhost { state: seen, orders, _keeping: keeping }
}

impl Localhost {
    pub fn state(&self) -> LocalhostState {
        self.state.borrow().clone()
    }

    /// Waits until the state is another one than `known`. After `Off`, nothing changes any more.
    pub async fn next(&self, known: &LocalhostState) -> Result<LocalhostState> {
        let mut state = self.state.clone();
        let next = state.wait_for(|state| state != known).await;
        next.map(|state| state.clone()).map_err(|_| over())
    }

    /// Replaces what was chosen. Connections to ports that aren't chosen any more end.
    pub async fn choose(&self, chosen: Chosen) -> Result<()> {
        self.orders.send(Order::Choose(chosen)).await.map_err(|_| over())
    }

    /// Puts a port of the workspace at another port of this device, or tries the same one again. An app with fixed
    /// addresses won't find it elsewhere.
    pub async fn put(&self, port: u16, at: u16) -> Result<()> {
        self.orders.send(Order::Put { port, at }).await.map_err(|_| over())
    }
}

fn over() -> Error {
    Error::conflict("localhost_off", "This workspace isn't used as localhost any more.")
}

struct Keeper {
    way: Arc<dyn Way>,
    chosen: Chosen,
    state: watch::Sender<LocalhostState>,
    orders: mpsc::Receiver<Order>,
    status: LocalhostStatus,
    /// Where ports are on this device, if not at the same number.
    moved: BTreeMap<u16, u16>,
    known: Vec<OpenPort>,
    /// The workspace is on this computer.
    is_here: bool,
    open: BTreeMap<u16, Opened>,
    /// Tried again only when the user says so or the server starts anew. Otherwise, this could take the port of a
    /// program that only restarts.
    refused: BTreeMap<u16, PortState>,
    /// What the hub calls this now. Nothing while it can't be reached.
    id: watch::Sender<Option<String>>,
    room: Arc<Semaphore>,
    all: CancellationToken,
    _end: DropGuard,
}

struct Opened {
    at: u16,
    _listening: Vec<AbortOnDropHandle<()>>,
    connections: DropGuard,
}

impl Keeper {
    async fn keep(mut self, workspace: String) {
        let mut pause = SHORTEST_BREAK;
        let mut lost_at = None;
        loop {
            let way = Arc::clone(&self.way);
            let follow = async { timeout(SILENCE, way.follow(content(&workspace))).await };
            let refusal = match self.while_ordered(follow).await {
                Ok(Ok(told)) => {
                    let end = self.listen_to(told).await;
                    if self.id.send_replace(None).is_some() {
                        (pause, lost_at) = (SHORTEST_BREAK, None);
                    }
                    end
                }
                Ok(Err(refusal)) => refusal,
                Err(_) => lost(),
            };
            let Refusal { code, message, is_final } = refusal;
            if is_final {
                self.open.clear();
                self.status = LocalhostStatus::Off { code, message };
                self.known.clear();
                self.chosen = Chosen::Only(BTreeSet::new());
                self.show();
                return;
            }
            self.status = LocalhostStatus::Away { code, message };
            if lost_at.get_or_insert_with(Instant::now).elapsed() > KEPT {
                self.known.clear();
            }
            self.update().await;
            self.while_ordered(sleep(pause)).await;
            pause = (pause * 2).min(LONGEST_BREAK);
        }
    }

    /// The user can change things at any time.
    async fn while_ordered<T>(&mut self, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        loop {
            select! {
                done = &mut work => return done,
                Some(order) = self.orders.recv() => self.follow_order(order).await,
            }
        }
    }

    async fn follow_order(&mut self, order: Order) {
        match order {
            Order::Choose(chosen) => self.chosen = chosen,
            Order::Put { port, at } => {
                self.moved.insert(port, at);
                self.refused.remove(&port);
            }
        }
        self.update().await;
    }

    /// Returns why it ended.
    async fn listen_to(&mut self, mut told: Told) -> Refusal {
        let mut reader = Reader::default();
        loop {
            let piece = self.while_ordered(timeout(SILENCE, told.next())).await;
            let Ok(Some(Ok(piece))) = piece else { return lost() };
            let Ok(all) = reader.read(&piece) else { return lost() };
            for news in all {
                match news {
                    News::On { id, place } => {
                        self.is_here = match &place {
                            Some(place) => is_here(place).await,
                            None => false,
                        };
                        self.id.send_replace(Some(id));
                    }
                    News::Ports { ports, problem } => {
                        self.known = ports;
                        self.status = match problem {
                            None => LocalhostStatus::On,
                            Some(code) => {
                                let message = "The machine of the workspace can't be reached.".into();
                                LocalhostStatus::Away { code, message }
                            }
                        };
                        self.update().await;
                    }
                    News::Off { reason } => return off(reason),
                }
            }
        }
    }

    fn place(&self, port: u16) -> u16 {
        self.moved.get(&port).copied().unwrap_or(port)
    }

    fn is_wanted(&self, port: &OpenPort) -> bool {
        self.chosen.has(port.port) && !(self.is_here && port.is_reached_from_its_computer())
    }

    async fn update(&mut self) {
        let wanted: BTreeSet<_> =
            self.known.iter().filter(|port| self.is_wanted(port)).map(|port| port.port).collect();
        self.refused.retain(|port, _| wanted.contains(port));
        let gone: Vec<_> = self
            .open
            .iter()
            .filter(|(port, open)| !wanted.contains(port) || open.at != self.place(**port))
            .map(|(port, _)| *port)
            .collect();
        for port in gone {
            let Some(open) = self.open.remove(&port) else { continue };
            // A server that stops can still finish what it was doing.
            if self.chosen.has(port) && open.at == self.place(port) {
                open.connections.disarm();
            }
        }
        let others: Vec<_> = self.known.iter().map(|port| port.port).collect();
        for port in wanted {
            if self.open.contains_key(&port)
                || self.refused.contains_key(&port)
                || self.open.len() >= MOST_PORTS
            {
                continue;
            }
            let at = self.place(port);
            match listen(at, &others).await {
                Ok(listeners) => {
                    let opened = self.serve(listeners, port, at);
                    self.open.insert(port, opened);
                }
                Err(refused) => {
                    self.refused.insert(port, refused);
                }
            }
        }
        self.show();
    }

    fn serve(&self, listeners: Vec<TcpListener>, port: u16, at: u16) -> Opened {
        let end = self.all.child_token();
        let listening = listeners.into_iter().map(|listener| {
            let door = Door {
                way: Arc::clone(&self.way),
                id: self.id.subscribe(),
                room: Arc::clone(&self.room),
                end: end.clone(),
                port,
            };
            AbortOnDropHandle::new(tokio::spawn(door.serve(listener)))
        });
        Opened { at, _listening: listening.collect(), connections: end.clone().drop_guard() }
    }

    fn show(&self) {
        let mut ports: BTreeMap<u16, LocalPort> = BTreeMap::new();
        if let Chosen::Only(chosen) = &self.chosen {
            let waiting = |port: &u16| LocalPort { port: *port, name: None, state: PortState::Waiting };
            ports.extend(chosen.iter().map(|port| (*port, waiting(port))));
        }
        for known in &self.known {
            let port = known.port;
            let state = if self.is_here && known.is_reached_from_its_computer() {
                PortState::AlreadyHere
            } else if !self.chosen.has(port) {
                PortState::NotChosen
            } else if let Some(open) = self.open.get(&port) {
                PortState::Forwarded { at: open.at }
            } else {
                self.refused.get(&port).copied().unwrap_or(PortState::TooMany)
            };
            ports.insert(port, LocalPort { port, name: Some(known.name.clone()), state });
        }
        let now = LocalhostState { status: self.status.clone(), ports: ports.into_values().collect() };
        self.state.send_if_modified(|state| {
            let is_new = *state != now;
            *state = now;
            is_new
        });
    }
}

/// Where programs of this device come in.
struct Door {
    way: Arc<dyn Way>,
    id: watch::Receiver<Option<String>>,
    room: Arc<Semaphore>,
    end: CancellationToken,
    port: u16,
}

impl Door {
    async fn serve(self, listener: TcpListener) {
        loop {
            let Ok(place) = Arc::clone(&self.room).acquire_owned().await else { return };
            let Ok((stream, _)) = listener.accept().await else {
                sleep(PAUSE).await;
                continue;
            };
            let Ok(local) = Local::new(stream) else { continue };
            let Some(id) = self.id.borrow().clone() else { continue };
            let path = format!("/v1/localhost/{id}/ports/{}/connections", self.port);
            let (way, end) = (Arc::clone(&self.way), self.end.clone());
            tokio::spawn(async move {
                let carried = end.run_until_cancelled(way.pass(&path, local)).await;
                if let Some(Err(error)) = carried {
                    tracing::debug!("a connection to a port of a workspace broke off: {error}");
                }
                drop(place);
            });
        }
    }
}

fn lost() -> Refusal {
    let message = "The connection to the hub was lost.".into();
    Refusal { code: "hub_unavailable".into(), message, is_final: false }
}

fn off(reason: String) -> Refusal {
    let message = match reason.as_str() {
        "replaced" => "This app uses the workspace as localhost in another place now.",
        "workspace_gone" => "The workspace is gone.",
        _ => "It was turned off.",
    };
    Refusal { code: reason, message: message.into(), is_final: true }
}

#[cfg(test)]
#[path = "viewer_localhost_tests.rs"]
mod tests;
