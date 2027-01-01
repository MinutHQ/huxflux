//! One program in a terminal, and the end of what it printed.

use std::{
    collections::VecDeque,
    process::ExitStatus,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{TerminalEnd, TerminalOutput, TerminalSize};
use huxflux_sandbox::Ready;
use tokio::{
    process::Command,
    sync::{mpsc, watch},
};
use tokio_util::sync::CancellationToken;

use crate::{runner_commands::lock, runner_processes::Started};

/// What each terminal keeps of its output. Older output is gone for those who haven't read it.
pub(crate) const KEPT: usize = 1024 * 1024;
/// Sent at once.
const PIECE: usize = 64 * 1024;
/// Until the program reads them. After that, whoever types waits.
const JOBS: usize = 64;
/// What a program left running can still write after the shell has ended.
#[cfg(unix)]
const LAST_WORDS: Duration = Duration::from_millis(500);
/// For the shell to end what it started.
#[cfg(unix)]
const GRACE: Duration = Duration::from_secs(1);

pub(crate) enum Job {
    Text(String),
    Size(TerminalSize),
}

/// Copies are the same terminal. It ends when `end` is called.
#[derive(Clone)]
pub(crate) struct Session {
    output: Arc<watch::Sender<Output>>,
    jobs: mpsc::Sender<Job>,
    end: CancellationToken,
    size: Arc<Mutex<TerminalSize>>,
    program: Option<u32>,
}

#[derive(Default)]
struct Output {
    /// How much came before what is kept.
    start: u64,
    kept: VecDeque<u8>,
    ended: Option<TerminalEnd>,
}

impl Output {
    fn add(&mut self, content: &[u8]) {
        self.kept.extend(content);
        let too_much = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..too_much);
        self.start += too_much as u64;
    }

    fn total(&self) -> u64 {
        self.start + self.kept.len() as u64
    }

    fn has_news(&self, known: u64) -> bool {
        known != self.total() || self.ended.is_some()
    }

    /// `None` if there is nothing new.
    fn after(&self, known: u64) -> Option<TerminalOutput> {
        if !self.has_news(known) {
            return None;
        }
        let total = self.total();
        let from = known.clamp(self.start, total);
        let skipped = usize::try_from(from - self.start).unwrap_or(usize::MAX);
        let piece: Vec<u8> = self.kept.iter().skip(skipped).take(PIECE).copied().collect();
        let ended = self.ended.filter(|_| from + piece.len() as u64 == total);
        Some(TerminalOutput { from, base64: STANDARD.encode(piece), ended })
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.kept.iter().copied().collect::<Vec<u8>>()).into_owned()
    }
}

impl Session {
    /// `keep` holds the connections of a program with limits.
    pub(crate) fn start(
        command: Command,
        size: TerminalSize,
        keep: Option<Ready>,
        started: Started,
    ) -> Result<Self> {
        let (jobs, waiting) = mpsc::channel(JOBS);
        let mut session = Self {
            output: Arc::new(watch::Sender::new(Output::default())),
            jobs,
            end: CancellationToken::new(),
            size: Arc::new(Mutex::new(size)),
            program: None,
        };
        session.program = run(&session, command, waiting, keep, started)?;
        Ok(session)
    }

    pub(crate) fn end(&self) {
        self.end.cancel();
    }

    pub(crate) fn ended(&self) -> Option<TerminalEnd> {
        self.output.borrow().ended
    }

    /// The process that was started in it, as long as it runs.
    pub(crate) fn program(&self) -> Option<u32> {
        self.program.filter(|_| self.ended().is_none())
    }

    pub(crate) fn size(&self) -> TerminalSize {
        *lock(&self.size)
    }

    pub(crate) async fn pass(&self, job: Job) -> Result<()> {
        let size = if let Job::Size(size) = job { Some(size) } else { None };
        self.jobs
            .send(job)
            .await
            .map_err(|_| Error::conflict("terminal_ended", "This terminal has ended."))?;
        if let Some(size) = size {
            *lock(&self.size) = size;
        }
        Ok(())
    }

    /// Waits for a while if nothing is new. Then the answer is empty.
    pub(crate) async fn read(&self, after: u64, patience: Duration) -> TerminalOutput {
        let mut output = self.output.subscribe();
        let news = output.wait_for(|output| output.has_news(after));
        let found = match tokio::time::timeout(patience, news).await {
            Ok(Ok(output)) => output.after(after),
            _ => None,
        };
        found.unwrap_or(TerminalOutput { from: after, ..TerminalOutput::default() })
    }

    /// Returns how it ended, and the end of what it printed.
    pub(crate) async fn finished(&self) -> (TerminalEnd, String) {
        let mut output = self.output.subscribe();
        match output.wait_for(|output| output.ended.is_some()).await {
            Ok(output) => (output.ended.unwrap_or(TerminalEnd { exit: None }), output.text()),
            Err(_) => (TerminalEnd { exit: None }, String::new()),
        }
    }
}

fn as_end(status: std::io::Result<ExitStatus>) -> TerminalEnd {
    TerminalEnd { exit: status.ok().and_then(|status| status.code()) }
}

#[cfg(not(unix))]
fn run(_: &Session, _: Command, _: mpsc::Receiver<Job>, _: Option<Ready>, _: Started) -> Result<Option<u32>> {
    Err(Error::conflict("not_supported", "Terminals don't work on this system yet."))
}

#[cfg(unix)]
fn run(
    session: &Session,
    command: Command,
    mut jobs: mpsc::Receiver<Job>,
    keep: Option<Ready>,
    started: Started,
) -> Result<Option<u32>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let failed = |error: pty_process::Error| Error::internal(anyhow::Error::from(error));
    let as_size = |size: TerminalSize| pty_process::Size::new(size.rows, size.columns);
    let (terminal, inside) = pty_process::open().map_err(failed)?;
    terminal.resize(as_size(session.size())).map_err(failed)?;
    let mut child = pty_process::Command::from(command).kill_on_drop(true).spawn(inside).map_err(failed)?;
    let group = child.id();
    started.process.store(group.unwrap_or_default(), std::sync::atomic::Ordering::Release);
    let (mut from, mut to) = terminal.into_split();
    let (output, end) = (Arc::clone(&session.output), session.end.clone());
    tokio::spawn(async move {
        let reading = async {
            let mut part = vec![0; PIECE];
            // Fails when no program has the terminal open any more.
            while let Ok(size @ 1..) = from.read(&mut part).await {
                output.send_modify(|output| output.add(part.get(..size).unwrap_or_default()));
            }
        };
        let writing = async {
            while let Some(job) = jobs.recv().await {
                match job {
                    Job::Text(text) => _ = to.write_all(text.as_bytes()).await,
                    Job::Size(size) => _ = to.resize(as_size(size)),
                }
            }
        };
        let ending = async {
            tokio::select! {
                status = child.wait() => as_end(status),
                () = end.cancelled() => {
                    signal(group, rustix::process::Signal::HUP);
                    if tokio::time::timeout(GRACE, child.wait()).await.is_err() {
                        signal(group, rustix::process::Signal::KILL);
                        child.wait().await.ok();
                    }
                    TerminalEnd { exit: None }
                }
            }
        };
        tokio::pin!(reading, writing, ending);
        let (mut is_read, mut is_written) = (false, false);
        let ended = loop {
            tokio::select! {
                () = &mut reading, if !is_read => is_read = true,
                () = &mut writing, if !is_written => is_written = true,
                ended = &mut ending => break ended,
            }
        };
        #[cfg(target_os = "macos")]
        if keep.is_some() {
            end_session(group).await;
        }
        if !is_read {
            tokio::time::timeout(LAST_WORDS, reading).await.ok();
        }
        let replaced = keep.as_ref().and_then(Ready::replaced);
        drop((keep, started));
        output.send_modify(|output| {
            if let Some(path) = replaced {
                let path = path.display();
                output.add(
                    format!("\r\n{path} changed, so this terminal was ended to keep it closed.\r\n")
                        .as_bytes(),
                );
            }
            output.ended = Some(ended);
        });
    });
    Ok(group)
}

/// Jobs in the background have groups of their own. Elsewhere, the limits end everything that was started in them.
#[cfg(target_os = "macos")]
async fn end_session(shell: Option<u32>) {
    use rustix::process::{Pid, Signal, getsid, kill_process};

    let Some(session) = shell.and_then(|id| Pid::from_raw(id.cast_signed())) else { return };
    // Again, because one can start another meanwhile.
    for _ in 0..20 {
        let Ok(all) = Command::new("/bin/ps").args(["-axo", "pid="]).output().await else {
            return;
        };
        let mut is_any_left = false;
        for id in String::from_utf8_lossy(&all.stdout).split_whitespace().filter_map(|id| id.parse().ok()) {
            if let Some(id) = Pid::from_raw(id)
                && getsid(Some(id)) == Ok(session)
            {
                is_any_left |= kill_process(id, Signal::KILL).is_ok();
            }
        }
        if !is_any_left {
            return;
        }
    }
}

#[cfg(unix)]
fn signal(group: Option<u32>, signal: rustix::process::Signal) {
    if let Some(id) = group.and_then(|id| rustix::process::Pid::from_raw(id.cast_signed())) {
        // Fails if everything has ended already.
        rustix::process::kill_process_group(id, signal).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(output: Option<TerminalOutput>) -> Option<(u64, usize, bool)> {
        output.map(|output| {
            (output.from, STANDARD.decode(output.base64).unwrap().len(), output.ended.is_some())
        })
    }

    #[test]
    fn a_reader_continues_or_learns_what_it_missed() {
        let mut output = Output::default();
        assert_eq!(told(output.after(0)), None);
        output.add(b"abc");
        assert_eq!(told(output.after(1)), Some((1, 2, false)));
        assert_eq!(told(output.after(3)), None);
        assert_eq!(told(output.after(9)), Some((3, 0, false)), "from a terminal that isn't this one");

        output.add(&vec![b'x'; KEPT]);
        assert_eq!(output.kept.len(), KEPT);
        assert_eq!(told(output.after(1)), Some((3, PIECE, false)));

        output.ended = Some(TerminalEnd { exit: Some(0) });
        let total = 3 + KEPT as u64;
        assert_eq!(told(output.after(3)), Some((3, PIECE, false)), "not before everything was read");
        assert_eq!(told(output.after(total - 1)), Some((total - 1, 1, true)));
        assert_eq!(told(output.after(total)), Some((total, 0, true)));
    }
}
