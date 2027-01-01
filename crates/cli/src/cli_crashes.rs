//! Notices when a part of Huxflux ends unexpectedly, saves a report and tells the user if the hub can't start.

use std::{
    collections::VecDeque,
    fs::OpenOptions,
    path::{Path, PathBuf},
    process::ExitStatus,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use huxflux_blackbox::{About, Blackbox, Crash, Running, boot, end_of, is_crash, last_lines, watch_panics};
use huxflux_protocol::{CrashEnd, CrashedPart};
use jiff::Timestamp;
use tokio::{sync::Notify, task::spawn_blocking, time::timeout};

use crate::{cli_begin::Begun, cli_log};

/// Starting again is more important than a report.
const LONGEST: Duration = Duration::from_secs(5);
const LONGEST_TELLING: Duration = Duration::from_secs(20);
/// A hub that works for less than this hasn't started.
pub(crate) const STEADY: Duration = Duration::from_secs(60);
const MOST_LINES: usize = 200;
const LONGEST_LINE: usize = 16 * 1024;
const TOO_LONG: &[u8] = b"[a very long line]";

/// The last lines that another process wrote.
#[derive(Clone, Default)]
pub(crate) struct LastLines(Arc<Mutex<VecDeque<Vec<u8>>>>);

impl LastLines {
    pub(crate) fn add(&self, part: &[u8]) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for piece in part.split_inclusive(|byte| *byte == b'\n') {
            match lines.back_mut() {
                // The rest of it. Half a secret wouldn't be recognized, so nothing of the line is kept.
                Some(line) if line == TOO_LONG => line.extend(piece.ends_with(b"\n").then_some(b'\n')),
                Some(line) if !line.ends_with(b"\n") => {
                    line.extend(piece);
                    if line.len() > LONGEST_LINE {
                        TOO_LONG.clone_into(line);
                    }
                }
                _ => lines.push_back(piece.to_vec()),
            }
        }
        let extra = lines.len().saturating_sub(MOST_LINES);
        lines.drain(..extra);
    }

    pub(crate) fn take(&self) -> Vec<String> {
        let lines = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        lines.iter().map(|line| String::from_utf8_lossy(line).trim_end().to_owned()).collect()
    }
}

/// How a process that this one started has ended.
pub(crate) struct Ended {
    pub(crate) part: CrashedPart,
    pub(crate) process: Option<u32>,
    pub(crate) status: ExitStatus,
    pub(crate) log: Vec<String>,
    pub(crate) was_ready: bool,
    pub(crate) was_steady: bool,
    /// The version before it is started again.
    pub(crate) is_trial: bool,
}

/// For the process that starts the others again.
#[derive(Clone)]
pub(crate) struct Crashes {
    blackbox: Blackbox,
    hub_home: PathBuf,
    log_file: PathBuf,
    /// Otherwise the user sees in the terminal that it doesn't start.
    in_background: bool,
    /// Tells the hub to look.
    pub(crate) saved: Arc<Notify>,
}

impl Crashes {
    pub(crate) fn new(begun: &Begun, home: &Path, in_background: bool) -> Self {
        let saved = Arc::new(Notify::new());
        let (blackbox, log_file) = (begun.blackbox.clone(), begun.log_file.clone());
        Self { blackbox, hub_home: home.join("hub"), log_file, in_background, saved }
    }

    /// Ends soon, whatever happens, because nothing is started again before that.
    pub(crate) async fn ended(&self, ended: Ended) {
        let (part, is_start) = (ended.part, !ended.was_ready);
        if is_start && !ended.is_trial && !self.in_background {
            return;
        }
        let is_failed_start = part == CrashedPart::Hub && !ended.was_steady && !ended.is_trial;
        if is_crash(ended.status) && !(is_start && self.is_another_hub_running()) {
            let (blackbox, log_file) = (self.blackbox.clone(), self.log_file.clone());
            let saving = spawn_blocking(move || {
                let at_ms = Timestamp::now().as_millisecond();
                let Ended { part, process, status, log, .. } = ended;
                // One that said nothing ended while others were talking, which is the next best thing to know.
                let log = if log.is_empty() { last_lines(&log_file).0 } else { log };
                let crash = Crash { part, plugin: None, at_ms, ended: end_of(status), process, log };
                blackbox.save(&blackbox.report(crash, &[]))
            });
            match timeout(LONGEST, saving).await {
                Ok(Ok(Ok(()))) => self.saved.notify_one(),
                Ok(Ok(Err(error))) => tracing::error!("saving a report about the crash failed: {error}"),
                Ok(Err(error)) => tracing::error!("making a report about the crash failed: {error}"),
                Err(_) => tracing::error!("saving a report about the crash took too long"),
            }
            if is_failed_start {
                self.start_failed().await;
            }
        }
    }

    /// The hub works for a while, or was stopped as it should.
    pub(crate) async fn steady(&self) {
        let blackbox = self.blackbox.clone();
        timeout(LONGEST, spawn_blocking(move || blackbox.started())).await.ok();
    }

    /// The hub can't say it, so this process does. Settings that can't be read count too.
    pub(crate) async fn start_failed(&self) {
        let blackbox = self.blackbox.clone();
        let counting = spawn_blocking(move || blackbox.start_failed(Timestamp::now().as_millisecond()));
        let Ok(Ok(starts)) = timeout(LONGEST, counting).await else { return };
        if !starts.is_to_tell() {
            return;
        }
        let computer = &self.blackbox.about.computer;
        let telling = huxflux_hub::tell_that_the_hub_cannot_start(&self.hub_home, computer, starts.failed);
        match timeout(LONGEST_TELLING, telling).await {
            Ok(Ok(true)) => {
                let blackbox = self.blackbox.clone();
                timeout(LONGEST, spawn_blocking(move || blackbox.told(starts))).await.ok();
            }
            // After the next try, perhaps.
            Ok(Ok(false)) => {}
            Ok(Err(error)) => tracing::warn!("nobody can be told that the hub can't start: {error:#}"),
            Err(_) => tracing::warn!("telling the user that the hub can't start took too long"),
        }
    }

    /// Then the user has Huxflux running already, and this one only has to end.
    fn is_another_hub_running(&self) -> bool {
        let lock = OpenOptions::new().write(true).open(self.hub_home.join("hub.lock"));
        lock.is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    }
}

/// For a process that no other one of ours watches.
#[derive(Clone)]
pub(crate) struct Alone {
    blackbox: Blackbox,
    part: CrashedPart,
    running: Arc<Option<Running>>,
    was_ready: Arc<AtomicBool>,
}

impl Alone {
    /// Reports how the one before ended, if it was never asked to stop. Call it before anything is logged.
    pub(crate) fn begin(blackbox: Blackbox, part: CrashedPart, log: &Path) -> Self {
        let begun = blackbox.begin(part, boot().as_deref());
        if let Some((_, Some(earlier))) = &begun {
            let (lines, at_ms) = last_lines(log);
            let text = "ended without a word. Something killed it, such as the system when memory ran out";
            let ended = CrashEnd { text: text.into(), ..CrashEnd::default() };
            let at_ms = at_ms.unwrap_or_else(|| Timestamp::now().as_millisecond());
            let process = Some(earlier.process);
            let crash = Crash { part, plugin: None, at_ms, ended, process, log: lines };
            // Nothing is logged yet, and the diagnostics show that something is missing.
            blackbox.save(&blackbox.report(crash, &[])).ok();
        }
        let running = Arc::new(begun.map(|(running, _)| running));
        Self { blackbox, part, running, was_ready: Arc::default() }
    }

    pub(crate) fn ready(&self) {
        self.was_ready.store(true, Ordering::Relaxed);
    }

    /// From now on, however it ends, that is no crash.
    pub(crate) fn stopping(&self) {
        if let Some(running) = self.running.as_ref() {
            running.stopping();
        }
    }

    /// It ends by itself. An error before it was ready is one that the user sees.
    pub(crate) fn ended(&self, error: Option<&anyhow::Error>, log: &Path) {
        let is_crash = self.part != CrashedPart::Main && self.was_ready.load(Ordering::Relaxed);
        if let (true, Some(error)) = (is_crash, error) {
            let ended =
                CrashEnd { code: Some(1), signal: None, text: format!("ended with an error: {error:#}") };
            let (process, at_ms) = (Some(std::process::id()), Timestamp::now().as_millisecond());
            let crash =
                Crash { part: self.part, plugin: None, at_ms, ended, process, log: last_lines(log).0 };
            if let Err(error) = self.blackbox.save(&self.blackbox.report(crash, &[])) {
                tracing::error!("saving a report about the crash failed: {error}");
            }
        }
        self.stopping();
    }
}

/// What every process of ours does first. The reports of all are in the same folder.
pub(crate) fn blackbox(home: &Path) -> Blackbox {
    let blackbox = Blackbox::new(home, About::here(huxflux_releases::running_text()));
    watch_panics(blackbox.clone());
    blackbox
}

/// Of each that runs alone, because two can't share a log.
pub(crate) fn log_of(home: &Path, part: CrashedPart) -> PathBuf {
    match part {
        CrashedPart::Hub => cli_log::path(home).with_file_name("hub.log"),
        CrashedPart::Runner => cli_log::path(home).with_file_name("runner.log"),
        CrashedPart::Main | CrashedPart::Plugin => cli_log::path(home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_lines_are_kept_however_they_arrive() {
        let lines = LastLines::default();
        lines.add(b"one\ntw");
        lines.add(b"o\n");
        lines.add(b"three");
        assert_eq!(lines.take(), ["one", "two", "three"]);
        for number in 0..500 {
            lines.add(format!("{number}\n").as_bytes());
        }
        let kept = lines.take();
        assert_eq!((kept.len(), kept[0].as_str()), (MOST_LINES, "300"));
        for _ in 0..100 {
            lines.add(&[b'x'; 1000]);
        }
        lines.add(b"end\nnext\n");
        assert_eq!(lines.take(), ["[a very long line]", "next"]);
    }
}
