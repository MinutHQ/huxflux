//! What agents, terminals and setup scripts started here and still runs. The system says it, never what they print.

use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use huxflux_kernel::{AgentId, Error, Result, WorkspaceId};
use huxflux_processes::{Described, Hidden, Identity, MARK, Program, Reach, Reader, Root, stop};
use huxflux_protocol::{
    ListProcesses, OpenPort, PortReach, RunningProcess, StartedBy, StopProcess, WORKSPACE_PROCESSES,
};
use huxflux_sandbox::Back;
use tokio::{
    sync::Notify,
    task::spawn_blocking,
    time::{Instant, sleep, sleep_until},
};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    runner_buffer::{Buffer, Write},
    runner_commands::lock,
    runner_starters::{News, Seen, Starter, Who},
};

/// While something can start.
const OFTEN: Duration = Duration::from_secs(1);
/// While nobody works or types, and nothing has changed.
const SELDOM: Duration = Duration::from_millis(1900);
const RESTLESS: Duration = Duration::from_secs(10);
/// How long an idle agent waits at least and at most before it asks again whether its server still listens.
pub(crate) const LOOK_AGAIN: (Duration, Duration) = (Duration::from_secs(1), Duration::from_mins(1));
/// To end by itself.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// What `sandbox` puts around a program with limits.
const AROUND_LIMITED: usize = 3;

const NOT_SUPPORTED: &str = "not_supported";

pub(crate) struct Processes {
    pub(crate) inner: Arc<Inner>,
    _end: DropGuard,
}

pub(crate) struct Inner {
    /// Marks begin with it, because another Huxflux can run on this computer.
    prefix: String,
    /// The machine is a sandbox, so nothing outside can connect.
    in_sandbox: bool,
    places: Mutex<Places>,
    reader: Arc<tokio::sync::Mutex<Reader>>,
    news: Notify,
}

#[derive(Default)]
struct Places {
    all: HashMap<u64, Place>,
    newest: u64,
    /// The user typed something, so a program can start.
    typed: Option<Instant>,
}

struct Place {
    starter: Starter,
    process: Arc<AtomicU32>,
    known: Option<Identity>,
    limited: bool,
    hidden: Hidden,
    is_busy: bool,
    has_ended: bool,
    /// The way to its ports, if it has limits.
    back: Option<Back>,
}

/// Something that was started. It counts as open until this is dropped.
pub(crate) struct Started {
    inner: Arc<Inner>,
    number: u64,
    /// Belongs into its environment.
    pub(crate) mark: (&'static str, String),
    /// Wants the number of its process.
    pub(crate) process: Arc<AtomicU32>,
}

pub(crate) struct Found {
    pub(crate) starter: Starter,
    pub(crate) program: Program,
    pub(crate) described: Option<Described>,
}

impl Processes {
    pub(crate) fn new(buffer: Buffer, in_sandbox: bool) -> Self {
        let prefix = format!("{}/", buffer.id());
        let inner = Arc::new(Inner {
            reader: Arc::new(tokio::sync::Mutex::new(Reader::new(prefix.clone()))),
            prefix,
            in_sandbox,
            places: Mutex::default(),
            news: Notify::new(),
        });
        let end = CancellationToken::new();
        tokio::spawn(end.clone().run_until_cancelled_owned(watch(Arc::clone(&inner), buffer)));
        Self { inner, _end: end.drop_guard() }
    }

    /// Call it before the program starts.
    pub(crate) fn starting(&self, starter: Starter, limited: bool) -> Started {
        let process = Arc::new(AtomicU32::new(0));
        let hidden = match starter.who {
            Who::Agent(_) => Hidden::Everything,
            Who::Terminal(_) => Hidden::Program,
            Who::Setup(_) => Hidden::Nothing,
        };
        let place = Place {
            starter,
            process: Arc::clone(&process),
            known: None,
            limited,
            hidden,
            is_busy: false,
            has_ended: false,
            back: None,
        };
        let mut places = lock(&self.inner.places);
        places.newest += 1;
        let number = places.newest;
        places.all.insert(number, place);
        drop(places);
        self.inner.news.notify_one();
        let mark = (MARK, format!("{}{starter}", self.inner.prefix));
        Started { inner: Arc::clone(&self.inner), number, mark, process }
    }

    /// The user typed something in a terminal.
    pub(crate) fn typed(&self) {
        lock(&self.inner.places).typed = Some(Instant::now());
        self.inner.news.notify_one();
    }

    pub(crate) async fn list(&self, wanted: ListProcesses) -> Result<Vec<RunningProcess>> {
        let found = self.inner.read(true).await?;
        let open: Vec<_> = lock(&self.inner.places)
            .all
            .values()
            .filter(|place| !place.has_ended)
            .map(|place| place.starter.who)
            .collect();
        let is_wanted = |one: &Found| wanted.workspace.is_none_or(|id| id == one.starter.workspace);
        let shown =
            found.into_iter().filter(is_wanted).filter_map(|Found { starter, program, described }| {
                // Without it, it has just ended.
                let Described { name, command, started_at_ms } = described?;
                let (started_by, terminal) = match starter.who {
                    Who::Agent(_) => (StartedBy::Agent, None),
                    Who::Terminal(id) => (StartedBy::Terminal, Some(id)),
                    Who::Setup(id) => (StartedBy::Setup, Some(id)),
                };
                Some(RunningProcess {
                    id: name_of(program.top),
                    workspace: starter.workspace,
                    started_by,
                    terminal: terminal.filter(|_| open.contains(&starter.who)),
                    name,
                    command,
                    started_at_ms,
                    memory: program.memory,
                    processes: program.members.len(),
                    ports: self.inner.ports(&program),
                })
            });
        Ok(shown.collect())
    }

    /// Only a program of that workspace. It gets some time to end by itself.
    pub(crate) async fn stop(&self, StopProcess { workspace, process }: StopProcess) -> Result<()> {
        let found = self.inner.read(false).await?;
        let of_it = |one: &&Found| one.starter.workspace == workspace && name_of(one.program.top) == process;
        let top = found.iter().find(of_it).map(|one| one.program.top);
        let gone = || Error::not_found("process_not_found", "This process doesn't run any more.");
        let has_ended = stop(top.ok_or_else(gone)?, PATIENCE).await?;
        self.inner.news.notify_one();
        if has_ended {
            return Ok(());
        }
        Err(Error::conflict("process_stays", "The process can't be ended. The system may be holding it."))
    }

    /// Ends what is left of a workspace that goes away, because nobody could find it afterwards.
    pub(crate) async fn stop_all(&self, workspace: WorkspaceId) {
        let Ok(found) = self.inner.read(false).await else { return };
        let of_it = found.iter().filter(|one| one.starter.workspace == workspace);
        futures_util::future::join_all(of_it.map(|one| stop(one.program.top, PATIENCE))).await;
        self.inner.news.notify_one();
    }

    /// Whether a server that this agent started still listens. Never where the system can't say it.
    pub(crate) async fn serves(&self, agent: AgentId) -> bool {
        let is_server = |one: &Found| one.starter.who == Who::Agent(agent) && !one.program.ports.is_empty();
        match self.inner.read(false).await {
            Ok(found) => found.iter().any(is_server),
            // Look again later instead of ending a server by mistake.
            Err(error) => error.code() != NOT_SUPPORTED,
        }
    }
}

impl Started {
    /// The agent begins a turn. What it had until its first one is part of it, and what comes later is its work.
    pub(crate) async fn works(&self) {
        let is_new = self.change(|place| {
            place.is_busy = true;
            matches!(place.hidden, Hidden::Everything)
        });
        if is_new == Some(true) {
            let number = self.process.load(Ordering::Acquire);
            let look = move || Reader::identity(number).map_or_else(|| Ok(HashSet::new()), Reader::below);
            let helpers = spawn_blocking(look).await.ok().and_then(std::io::Result::ok).unwrap_or_default();
            self.change(|place| place.hidden = Hidden::These(helpers));
        }
        self.inner.news.notify_one();
    }

    /// Its limits close its ports to everything else.
    pub(crate) fn reached_by(&self, back: Option<Back>) {
        self.change(|place| place.back = back);
    }

    pub(crate) fn rests(&self) {
        self.change(|place| place.is_busy = false);
        self.inner.news.notify_one();
    }

    fn change<T>(&self, change: impl FnOnce(&mut Place) -> T) -> Option<T> {
        lock(&self.inner.places).all.get_mut(&self.number).map(change)
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // Its process needs a moment to end, and is no program of its own until then.
        self.change(|place| place.has_ended = true);
        self.inner.news.notify_one();
    }
}

impl Inner {
    pub(crate) async fn read(self: &Arc<Self>, describe: bool) -> Result<Vec<Found>> {
        // One at a time, because it remembers what it has read.
        let mut reader = Arc::clone(&self.reader).lock_owned().await;
        let inner = Arc::clone(self);
        let look = move || {
            let roots = inner.roots();
            let programs = reader.read(&roots)?;
            let found = programs.into_iter().filter_map(|program| {
                let starter = program.mark.strip_prefix(&inner.prefix)?.parse().ok()?;
                let described = if describe { reader.describe(&program) } else { None };
                Some(Found { starter, program, described })
            });
            Ok(found.collect())
        };
        spawn_blocking(look).await?.map_err(|error: std::io::Error| match error.kind() {
            ErrorKind::Unsupported => {
                Error::conflict(NOT_SUPPORTED, "Running processes can't be listed on this system yet.")
            }
            _ => error.into(),
        })
    }

    /// To what this starter runs with limits. Newest first.
    pub(crate) fn ways_back(&self, starter: Starter) -> Vec<Back> {
        let places = lock(&self.places);
        let is_open = |(_, place): &(&u64, &Place)| place.starter == starter && !place.has_ended;
        let mut open: Vec<_> = places.all.iter().filter(is_open).collect();
        open.sort_by_key(|(number, _)| std::cmp::Reverse(**number));
        open.into_iter().filter_map(|(_, place)| place.back.clone()).collect()
    }

    fn roots(&self) -> Vec<Root> {
        let mut places = lock(&self.places);
        places.all.retain(|_, place| {
            let number = place.process.load(Ordering::Acquire);
            let now = Reader::identity(number).filter(|_| number != 0);
            // Once it has ended, another process can have its number.
            place.known = place.known.or(now.filter(|_| !place.has_ended));
            !place.has_ended || (now.is_some() && now == place.known)
        });
        let root = |place: &Place| {
            Some(Root {
                mark: format!("{}{}", self.prefix, place.starter).into(),
                process: place.known?,
                around: if place.limited { AROUND_LIMITED } else { 0 },
                limited: place.limited,
                hidden: place.hidden.clone(),
            })
        };
        places.all.values().filter_map(root).collect()
    }

    fn ports(&self, program: &Program) -> Vec<OpenPort> {
        let ports = program.ports.iter().map(|port| OpenPort {
            port: port.number,
            reach: match port.reach {
                _ if self.in_sandbox => PortReach::Closed,
                Reach::Closed => PortReach::Closed,
                Reach::ThisComputer => PortReach::ThisComputer,
                Reach::Network => PortReach::Network,
            },
        });
        ports.collect()
    }

    fn is_restless(&self, now: Instant) -> bool {
        let places = lock(&self.places);
        let is_recent = |at: Instant| now.duration_since(at) < RESTLESS;
        places.typed.is_some_and(is_recent) || places.all.values().any(|place| place.is_busy)
    }

    fn is_empty(&self) -> bool {
        lock(&self.places).all.is_empty()
    }
}

/// Tells the hub when something changed. Does nothing at all while nothing runs.
async fn watch(inner: Arc<Inner>, buffer: Buffer) {
    let mut news = News::default();
    let mut last_change = Instant::now();
    loop {
        let began = Instant::now();
        let found = match inner.read(false).await {
            Ok(found) => found,
            Err(error) if error.code() == NOT_SUPPORTED => return,
            Err(error) => {
                tracing::warn!(%error, "can't read what runs on this machine");
                sleep(RESTLESS).await;
                continue;
            }
        };
        let seen = found.iter().map(|one| Seen {
            workspace: one.starter.workspace,
            process: one.program.top,
            ports: inner.ports(&one.program),
        });
        let told = news.read(seen.collect(), began.into_std());
        if !told.is_empty() {
            last_change = began;
        }
        for one in told {
            let Ok(data) = serde_json::to_value(one) else { continue };
            // Fails only when the runner is stopping.
            if buffer.add(Write::Event { kind: WORKSPACE_PROCESSES, data }).await.is_err() {
                return;
            }
        }
        if found.is_empty() && inner.is_empty() {
            inner.news.notified().await;
        } else {
            let is_restless = inner.is_restless(began) || began.duration_since(last_change) < RESTLESS;
            let pause = if is_restless { OFTEN } else { SELDOM };
            tokio::select! {
                () = sleep_until(began + pause) => {}
                () = inner.news.notified() => sleep_until(began + OFTEN).await,
            }
        }
    }
}

pub(crate) fn name_of(process: Identity) -> String {
    format!("{:x}-{:x}", process.started, process.pid)
}
