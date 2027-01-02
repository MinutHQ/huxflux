//! What a process that keeps running sets up before anything else: its log, how it is stopped, and the watch for
//! crashes.

use std::{path::PathBuf, sync::Arc};

use huxflux_blackbox::Blackbox;
use huxflux_protocol::CrashedPart;
use tokio::{io::AsyncReadExt, sync::Notify};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use crate::{
    cli_crashes::{Alone, blackbox, log_of},
    cli_log::{self, Log},
    cli_sandboxes::IN_SANDBOX,
    cli_settings::{Arguments, Command},
};

pub(crate) struct Begun {
    pub(crate) blackbox: Blackbox,
    /// Missing for a process that another one of ours started, which writes down what it says.
    pub(crate) log: Option<Log>,
    pub(crate) log_file: PathBuf,
    pub(crate) alone: Option<Alone>,
    /// It was asked to stop.
    pub(crate) stop: CancellationToken,
    /// The process that started this one saved a report about a crash.
    pub(crate) crash_saved: Arc<Notify>,
}

fn part(arguments: &Arguments) -> Option<CrashedPart> {
    match arguments.command {
        None | Some(Command::Start) => Some(CrashedPart::Main),
        Some(Command::Hub) => Some(CrashedPart::Hub),
        Some(Command::Runner(_)) => Some(CrashedPart::Runner),
        Some(_) => None,
    }
}

impl Begun {
    /// `None` for commands that end by themselves. Needs a running Tokio.
    pub(crate) fn new(arguments: &Arguments, filter: EnvFilter) -> anyhow::Result<Option<Self>> {
        let Some(part) = part(arguments) else {
            cli_log::begin(filter, None, true)?;
            return Ok(None);
        };
        let home = arguments.home()?;
        let blackbox = blackbox(&home);
        // Before the mark is made, or a stop in between would look like a crash.
        let asked = signals();
        let (stop, crash_saved) = (CancellationToken::new(), Arc::new(Notify::new()));
        let log_file = log_of(&home, if arguments.has_parent { CrashedPart::Main } else { part });
        // Sandboxes are paused and ended from outside, without a word.
        let is_watched = !arguments.has_parent && std::env::var_os(IN_SANDBOX).is_none();
        let alone = is_watched.then(|| Alone::begin(blackbox.clone(), part, &log_file));
        let file = (!arguments.has_parent).then_some(log_file.as_path());
        let log = cli_log::begin(filter, file, !arguments.in_background)?;
        let (stopping, parent, saved) = (stop.clone(), arguments.has_parent, Arc::clone(&crash_saved));
        let marked = alone.clone();
        tokio::spawn(async move {
            tokio::select! { () = asked => {}, () = parent_gone(parent, &saved) => {} }
            if let Some(alone) = marked {
                alone.stopping();
            }
            stopping.cancel();
        });
        Ok(Some(Self { blackbox, log, log_file, alone, stop, crash_saved }))
    }

    pub(crate) fn ready(&self) {
        if let Some(alone) = &self.alone {
            alone.ready();
        }
    }
}

/// A process that was started by another one also stops when that one is gone. Until then, each line says that there
/// is another report about a crash.
async fn parent_gone(has_parent: bool, crash_saved: &Notify) {
    if !has_parent {
        return std::future::pending().await;
    }
    let mut buffer = [0; 64];
    while !matches!(tokio::io::stdin().read(&mut buffer).await, Ok(0) | Err(_)) {
        crash_saved.notify_one();
    }
}

/// Listens from now on, not only when somebody waits for it.
#[cfg(unix)]
fn signals() -> impl Future<Output = ()> + use<> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut kinds = vec![SignalKind::terminate(), SignalKind::interrupt()];
    if hangup_ends_it() {
        kinds.push(SignalKind::hangup());
    }
    // What can't be listened for ends the process as usual.
    let listening: Vec<_> = kinds.into_iter().filter_map(|kind| signal(kind).ok()).collect();
    async move {
        let waiting: Vec<_> = listening
            .into_iter()
            .map(|mut signal| {
                Box::pin(async move {
                    if signal.recv().await.is_none() {
                        std::future::pending::<()>().await;
                    }
                })
            })
            .collect();
        if waiting.is_empty() {
            return std::future::pending().await;
        }
        futures_util::future::select_all(waiting).await;
    }
}

#[cfg(not(unix))]
async fn signals() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending().await
    }
}

/// When its terminal is closed. Not with `nohup`, which has the signal ignored, and listening would undo that.
#[cfg(unix)]
#[expect(clippy::disallowed_methods, reason = "one line of the system's own, before anything runs")]
fn hangup_ends_it() -> bool {
    use std::io::IsTerminal;
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let ignored = status.lines().find_map(|line| line.strip_prefix("SigIgn:"));
    match ignored.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok()) {
        Some(mask) => mask & 1 == 0,
        // `nohup` only leaves these as they are if they aren't a terminal.
        None => std::io::stdout().is_terminal() || std::io::stderr().is_terminal(),
    }
}
