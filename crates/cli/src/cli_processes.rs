use std::{
    convert::Infallible,
    path::PathBuf,
    process::{ExitStatus, Stdio},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use huxflux_kernel::{Retry, Service, Supervisor};
use huxflux_protocol::CrashedPart;
use huxflux_releases::{Order, Programs, Version, running_program, trial};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Notify, watch},
    task::JoinHandle,
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    cli_crashes::{Crashes, Ended, LastLines, STEADY},
    cli_log::Log,
    cli_settings::Settings,
    cli_switch::{Switching, TO_START},
};

/// How long each process gets to stop. Longer than what its own parts get.
pub(crate) const GRACE: Duration = Duration::from_secs(25);

/// For what a process said just before it ended.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// Why both processes have stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    Asked,
    /// To go on with this program instead.
    ForUpdate(PathBuf),
}

/// Runs the hub and a runner as two processes, so that agents continue when the hub is restarted.
pub(crate) async fn start(
    settings: &Settings,
    level: &str,
    log: Log,
    crashes: Crashes,
    stop: impl Future<Output = ()>,
) -> anyhow::Result<Stopped> {
    // Without links, because a link can lead to another version later.
    let program = running_program()?;
    let for_update = CancellationToken::new();
    let common = |command: &str| {
        let home = settings.home.to_string_lossy().into_owned();
        [command, "--has-parent", "--home", &home, "--log", level].map(ToOwned::to_owned).to_vec()
    };
    let (address, hub_ready) = watch::channel(None);
    let (switching, current) =
        (Switching::prepare(settings).await, Programs::new(&settings.home).link().join("huxflux"));
    let mut is_settled = switching.is_settled.subscribe();
    let hub = Kept {
        part: CrashedPart::Hub,
        name: "hub",
        program: program.clone(),
        before: program.clone(),
        arguments: common("hub"),
        extra: Extra::Listen(settings.listen.to_string()),
        ready: address,
        log: log.clone(),
        crashes: crashes.clone(),
        switching: Some(switching),
        for_update: for_update.clone(),
    };
    let runner = Kept {
        part: CrashedPart::Runner,
        name: "runner",
        before: program.clone(),
        program,
        arguments: common("runner"),
        extra: Extra::Hub(hub_ready),
        ready: watch::channel(None).0,
        log,
        crashes,
        switching: None,
        for_update: for_update.clone(),
    };
    // The runner stops first, so that the hub hears how its turns ended.
    let updated = async {
        for_update.cancelled().await;
        // Otherwise a new hub that fails a moment later would have nothing to go back to.
        is_settled.wait_for(|is_settled| *is_settled).await.ok();
    };
    let stop = async {
        tokio::select! { () = stop => Stopped::Asked, () = updated => Stopped::ForUpdate(current) }
    };
    let (mut stop, mut why) = (Box::pin(stop), Stopped::Asked);
    Supervisor::new(GRACE).with(hub).with(runner).run(async { why = (&mut stop).await }).await?;
    Ok(why)
}

/// A process that is started again whenever it ends.
struct Kept {
    part: CrashedPart,
    name: &'static str,
    program: PathBuf,
    /// What to go back to while a new version is tried.
    before: PathBuf,
    arguments: Vec<String>,
    extra: Extra,
    /// Gets the line that the process prints when it is ready.
    ready: watch::Sender<Option<String>>,
    /// Gets what the process says.
    log: Log,
    crashes: Crashes,
    /// Only the hub's version is changed while it runs.
    switching: Option<Switching>,
    for_update: CancellationToken,
}

enum Extra {
    Listen(String),
    Hub(watch::Receiver<Option<String>>),
}

/// What happened to a process.
enum Followed {
    Stop,
    Ended(ExitStatus),
    Switch(Version),
    /// A new version takes too long.
    NotReady,
}

/// One run of it.
struct Run {
    child: Child,
    process: Option<u32>,
    input: ChildStdin,
    output: ChildStdout,
    /// Ends when nobody can write to its standard error any more.
    copying: JoinHandle<()>,
    last: LastLines,
    started: Instant,
    /// Told once it is ready.
    ready: Arc<Notify>,
    was_ready: bool,
}

#[async_trait::async_trait]
impl Service for Kept {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn run(mut self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut retry = Retry::default();
        loop {
            let Some(extra) = stop.run_until_cancelled(self.extra()).await else { return Ok(()) };
            let mut run = self.spawn(&extra?)?;
            let status = match self.follow(&mut run, &stop).await? {
                Followed::Stop => return self.stop(run).await,
                Followed::Switch(version) => {
                    run.end().await?;
                    self.switch_to(version).await;
                    continue;
                }
                Followed::NotReady => {
                    run.child.kill().await?;
                    run.child.wait().await?
                }
                Followed::Ended(status) => status,
            };
            if self.is_trial() {
                let log = self.report(run, status).await;
                self.go_back(status, &log).await;
                continue;
            }
            let (worked_for, is_first) = (run.started.elapsed(), self.ready.borrow().is_none());
            if !is_first {
                tracing::error!("the {} ended unexpectedly and is started again: {status}", self.name);
            }
            // A stop doesn't wait for a report.
            if stop.run_until_cancelled(self.report(run, status)).await.is_none() {
                return Ok(());
            }
            if is_first {
                bail!("could not start: {status}");
            }
            if stop.run_until_cancelled(sleep(retry.after(worked_for))).await.is_none() {
                return Ok(());
            }
        }
    }
}

/// Tells the hub about other crashes, and notes when it has worked for a while.
async fn look_after(crashes: Crashes, input: &mut ChildStdin, ready: Arc<Notify>) -> Infallible {
    let steady = async {
        ready.notified().await;
        sleep(STEADY).await;
        crashes.steady().await;
    };
    let telling = async {
        loop {
            crashes.saved.notified().await;
            // It may have ended. The next one looks by itself when it starts.
            input.write_all(b"\n").await.ok();
        }
    };
    tokio::join!(steady, telling).1
}

impl Kept {
    /// It should stop, and ends with its input. If it doesn't, dropping it ends it.
    async fn stop(mut self: Box<Self>, run: Run) -> anyhow::Result<()> {
        let was_ready = run.was_ready;
        let Run { mut child, input, .. } = run;
        drop(input);
        child.wait().await?;
        if was_ready && self.part == CrashedPart::Hub {
            self.keep().await;
            self.crashes.steady().await;
        }
        Ok(())
    }

    fn is_trial(&self) -> bool {
        self.switching.as_ref().is_some_and(Switching::is_trial)
    }

    async fn switch_to(&mut self, version: Version) {
        let Some(switching) = &mut self.switching else { return };
        if let Some(program) = switching.to(version).await {
            self.before = std::mem::replace(&mut self.program, program);
        }
    }

    async fn keep(&mut self) {
        if let Some(switching) = &mut self.switching {
            switching.keep().await;
        }
    }

    async fn go_back(&mut self, status: ExitStatus, log: &[String]) {
        let last = log.iter().rev().find(|line| !line.trim().is_empty());
        let problem = format!("The new version didn't work ({status}). {}", last.map_or("", String::as_str));
        if let Some(switching) = &mut self.switching {
            switching.go_back(problem.trim().to_owned()).await;
        }
        self.program.clone_from(&self.before);
    }

    async fn follow(&mut self, run: &mut Run, stop: &CancellationToken) -> anyhow::Result<Followed> {
        let (crashes, ready) = (self.crashes.clone(), Arc::clone(&run.ready));
        let is_hub = self.part == CrashedPart::Hub;
        let (child, output, was_ready) = (&mut run.child, &mut run.output, &mut run.was_ready);
        tokio::select! {
            () = stop.cancelled() => Ok(Followed::Stop),
            ended = self.watch(child, output, &run.ready, was_ready) => ended,
            never = look_after(crashes, &mut run.input, ready), if is_hub => match never {},
        }
    }

    /// Returns what it said last.
    async fn report(&self, run: Run, status: ExitStatus) -> Vec<String> {
        // Something that it started can still write there, and nobody waits for that.
        timeout(LAST_WORDS, run.copying).await.ok();
        let log = run.last.take();
        let ended = Ended {
            part: self.part,
            process: run.process,
            status,
            log: log.clone(),
            was_ready: run.was_ready,
            was_steady: run.was_ready && run.started.elapsed() >= STEADY,
            is_trial: self.is_trial(),
        };
        self.crashes.ended(ended).await;
        log
    }

    /// What depends on the other process.
    async fn extra(&mut self) -> anyhow::Result<[String; 2]> {
        match &mut self.extra {
            Extra::Listen(address) => Ok(["--listen".into(), address.clone()]),
            Extra::Hub(url) => {
                let url = url.wait_for(Option::is_some).await.map(|url| url.clone());
                match url {
                    Ok(url) => Ok(["--hub".into(), url.unwrap_or_default()]),
                    // The hub could not start, and that is the error to show.
                    Err(_) => std::future::pending().await,
                }
            }
        }
    }

    fn spawn(&self, extra: &[String; 2]) -> anyhow::Result<Run> {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).args(extra).stdin(Stdio::piped()).stdout(Stdio::piped());
        command.stderr(Stdio::piped()).kill_on_drop(true);
        // Otherwise Ctrl+C in a terminal would reach all processes at once, in no order.
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn().with_context(|| format!("start the {}", self.name))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (input, output) = input.zip(output).context("no input or output")?;
        let last = LastLines::default();
        let problems = child.stderr.take().context("no standard error")?;
        let copying = tokio::spawn(self.log.clone().take(problems, last.clone()));
        let (process, started) = (child.id(), Instant::now());
        let (ready, was_ready) = (Arc::default(), false);
        Ok(Run { child, process, input, output, copying, last, started, ready, was_ready })
    }

    /// Also keeps a new version once it has worked for a while.
    async fn watch(
        &mut self,
        child: &mut Child,
        output: &mut ChildStdout,
        ready: &Notify,
        was_ready: &mut bool,
    ) -> anyhow::Result<Followed> {
        let (mut lines, mut is_open) = (BufReader::new(output).lines(), true);
        let mut trial_ends = Instant::now() + TO_START;
        loop {
            tokio::select! {
                biased;
                line = lines.next_line(), if is_open => match line? {
                    None => is_open = false,
                    Some(line) if !*was_ready => {
                        self.is_ready(line);
                        *was_ready = true;
                        trial_ends = Instant::now() + trial();
                        ready.notify_one();
                    }
                    Some(line) => match line.parse() {
                        Ok(Order::Switch(version)) if self.switching.is_some() && !self.is_trial() => {
                            return Ok(Followed::Switch(version));
                        }
                        Ok(Order::Finish) => self.for_update.cancel(),
                        _ => tracing::warn!("the {} can't ask for this: {line}", self.name),
                    },
                },
                status = child.wait() => return Ok(Followed::Ended(status?)),
                () = sleep_until(trial_ends), if self.is_trial() => {
                    if !*was_ready {
                        return Ok(Followed::NotReady);
                    }
                    self.keep().await;
                }
            }
        }
    }

    fn is_ready(&mut self, line: String) {
        if let Extra::Listen(address) = &mut self.extra {
            // Keeps the port, also if the hub could choose it.
            if let Some(host) = line.strip_prefix("http://") {
                host.clone_into(address);
            }
            tracing::info!("Huxflux runs at {line}");
        }
        self.ready.send_replace(Some(line));
    }
}

impl Run {
    /// For starting another one in its place.
    async fn end(self) -> anyhow::Result<()> {
        let Self { mut child, input, .. } = self;
        drop(input);
        if timeout(GRACE, child.wait()).await.is_err() {
            child.kill().await?;
        }
        Ok(())
    }
}
