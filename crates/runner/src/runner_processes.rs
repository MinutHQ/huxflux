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
use huxflux_protocol::{ListProcesses, OpenPort, PortReach, RunningProcess, StartedBy, StopProcess};
use huxflux_sandbox::Back;
use tokio::{sync::Notify, task::spawn_blocking, time::Instant};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    runner_buffer::Buffer,
    runner_commands::lock,
    runner_setup::Setup,
    runner_starters::{News, Starter, Who},
    runner_watch::watch,
};

/// To end by itself.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// What `sandbox` puts around a program with limits. On a Mac, it is one next to it instead.
const AROUND_LIMITED: usize = if cfg!(target_os = "macos") { 0 } else { 3 };

pub(crate) const NOT_SUPPORTED: &str = "not_supported";

pub(crate) struct Processes {
    pub(crate) inner: Arc<Inner>,
    _end: DropGuard,
}

pub(crate) struct Inner {
    /// Marks begin with it, because another Huxflux can run on this computer.
    prefix: String,
    /// The machine is a sandbox, so nothing outside can connect.
    in_sandbox: bool,
    pub(crate) places: Mutex<Places>,
    /// What the last look at everything found.
    pub(crate) seen: Mutex<News>,
    reader: Arc<tokio::sync::Mutex<Reader>>,
    pub(crate) news: Notify,
}

#[derive(Default)]
pub(crate) struct Places {
    pub(crate) all: HashMap<u64, Place>,
    newest: u64,
    /// The user typed something, so a program can start.
    pub(crate) typed: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    No,
    /// Not any more, but it was since the last look at everything.
    UntilNow,
    Yes,
}

pub(crate) struct Place {
    pub(crate) starter: Starter,
    process: Arc<AtomicU32>,
    known: Option<Identity>,
    limited: bool,
    hidden: Hidden,
    pub(crate) busy: Busy,
    /// When something that it started was last seen.
    pub(crate) last_work: Option<Instant>,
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
    pub(crate) fn new(buffer: Buffer, setup: &Setup) -> Self {
        let prefix = format!("{}/", buffer.id());
        let inner = Arc::new(Inner {
            reader: Arc::new(tokio::sync::Mutex::new(Reader::new(prefix.clone()))),
            prefix,
            in_sandbox: setup.sandbox.is_some(),
            seen: Mutex::new(News::new(setup.notice)),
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
            Who::Agent(_) | Who::SignIn(_) => Hidden::Everything,
            Who::Terminal(_) => Hidden::Program,
            Who::Setup(_) => Hidden::Nothing,
        };
        let place = Place {
            starter,
            process: Arc::clone(&process),
            known: None,
            limited,
            hidden,
            busy: Busy::No,
            last_work: None,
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
        let now = std::time::Instant::now();
        let is_wanted = |one: &Found| wanted.workspace.is_none_or(|id| id == one.starter.workspace);
        let shown =
            found.into_iter().filter(is_wanted).filter_map(|Found { starter, program, described }| {
                // Without it, it has just ended.
                let Described { name, command, started_at_ms } = described?;
                let (started_by, terminal) = match starter.who {
                    Who::Agent(_) => (StartedBy::Agent, None),
                    Who::Terminal(id) | Who::SignIn(id) => (StartedBy::Terminal, Some(id)),
                    Who::Setup(id) => (StartedBy::Setup, Some(id)),
                };
                let idle_since = lock(&self.inner.seen).idle_since(program.top, now);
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
                    agent_idle_since_ms: idle_since.map(|(since, _)| since),
                    left_running: idle_since.is_some_and(|(_, is_long)| is_long),
                })
            });
        let shown: Vec<_> = shown.collect();
        lock(&self.inner.seen).show(wanted.workspace, &shown);
        Ok(shown)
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

    /// Whether something that this agent started still runs. Never where the system can't say it.
    pub(crate) async fn work_for(&self, agent: AgentId) -> bool {
        match self.inner.read(false).await {
            Ok(found) => found.iter().any(|one| one.starter.who == Who::Agent(agent)),
            // Look again later instead of ending something by mistake.
            Err(error) => error.code() != NOT_SUPPORTED,
        }
    }
}

impl Started {
    /// The agent begins a turn. What it had until its first one is part of it, and what comes later is its work.
    pub(crate) async fn works(&self) {
        let is_new = self.change(|place| {
            place.busy = Busy::Yes;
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

    /// When something that the agent started was last seen. It is up to two seconds old, and leaves out short commands.
    pub(crate) fn last_work(&self) -> Option<Instant> {
        self.change(|place| place.last_work).flatten()
    }

    pub(crate) fn rests(&self) {
        self.change(|place| place.busy = Busy::UntilNow);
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
                has_keeper: place.limited && cfg!(target_os = "macos"),
                // On a Mac, programs inside see those outside, and can say that they belong to them.
                limited: place.limited && !cfg!(target_os = "macos"),
                hidden: place.hidden.clone(),
            })
        };
        places.all.values().filter_map(root).collect()
    }

    pub(crate) fn ports(&self, program: &Program) -> Vec<OpenPort> {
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
}

pub(crate) fn name_of(process: Identity) -> String {
    format!("{:x}-{:x}", process.started, process.pid)
}
