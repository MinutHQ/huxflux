use std::{
    convert::Infallible,
    env::current_exe,
    process::{ExitStatus, Stdio},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use huxflux_kernel::{Retry, Service, Supervisor};
use huxflux_protocol::CrashedPart;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Notify, watch},
    task::JoinHandle,
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    cli_crashes::{Crashes, Ended, LastLines, STEADY},
    cli_log::Log,
    cli_settings::Settings,
};

/// How long each process gets to stop. Longer than what its own parts get.
pub(crate) const GRACE: Duration = Duration::from_secs(25);

/// For what a process said just before it ended.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// Runs the hub and a runner as two processes, so that agents continue when the hub is restarted.
pub(crate) async fn start(
    settings: &Settings,
    level: &str,
    log: Log,
    crashes: Crashes,
    stop: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let program = current_exe()?;
    let common = |command: &str| {
        let home = settings.home.to_string_lossy().into_owned();
        [command, "--has-parent", "--home", &home, "--log", level].map(ToOwned::to_owned).to_vec()
    };
    let (address, hub_ready) = watch::channel(None);
    let hub = Kept {
        part: CrashedPart::Hub,
        name: "hub",
        program: program.clone(),
        arguments: common("hub"),
        extra: Extra::Listen(settings.listen.to_string()),
        ready: address,
        log: log.clone(),
        crashes: crashes.clone(),
    };
    let runner = Kept {
        part: CrashedPart::Runner,
        name: "runner",
        program,
        arguments: common("runner"),
        extra: Extra::Hub(hub_ready),
        ready: watch::channel(None).0,
        log,
        crashes,
    };
    // The runner stops first, so that the hub hears how its turns ended.
    Supervisor::new(GRACE).with(hub).with(runner).run(stop).await
}

/// A process that is started again whenever it ends.
struct Kept {
    part: CrashedPart,
    name: &'static str,
    program: std::path::PathBuf,
    arguments: Vec<String>,
    extra: Extra,
    /// Gets the line that the process prints when it is ready.
    ready: watch::Sender<Option<String>>,
    /// Gets what the process says.
    log: Log,
    crashes: Crashes,
}

enum Extra {
    Listen(String),
    Hub(watch::Receiver<Option<String>>),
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
            let Some(status) = self.follow(&mut run, &stop).await? else {
                // It stops when its input ends. If it doesn't, dropping it ends it.
                drop(run.input);
                run.child.wait().await?;
                if run.was_ready && self.part == CrashedPart::Hub {
                    self.crashes.steady().await;
                }
                return Ok(());
            };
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
    /// How it ended, or `None` once it should stop.
    async fn follow(
        &mut self,
        run: &mut Run,
        stop: &CancellationToken,
    ) -> anyhow::Result<Option<ExitStatus>> {
        let (crashes, ready) = (self.crashes.clone(), Arc::clone(&run.ready));
        let is_hub = self.part == CrashedPart::Hub;
        let (child, output, was_ready) = (&mut run.child, &mut run.output, &mut run.was_ready);
        tokio::select! {
            () = stop.cancelled() => Ok(None),
            ended = self.watch(child, output, &run.ready, was_ready) => ended.map(Some),
            never = look_after(crashes, &mut run.input, ready), if is_hub => match never {},
        }
    }

    async fn report(&self, run: Run, status: ExitStatus) {
        // Something that it started can still write there, and nobody waits for that.
        timeout(LAST_WORDS, run.copying).await.ok();
        let ended = Ended {
            part: self.part,
            process: run.process,
            status,
            log: run.last.take(),
            was_ready: run.was_ready,
            was_steady: run.was_ready && run.started.elapsed() >= STEADY,
        };
        self.crashes.ended(ended).await;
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

    async fn watch(
        &mut self,
        child: &mut Child,
        output: &mut ChildStdout,
        ready: &Notify,
        was_ready: &mut bool,
    ) -> anyhow::Result<ExitStatus> {
        let mut lines = BufReader::new(output).lines();
        if let Some(line) = lines.next_line().await? {
            if let Extra::Listen(address) = &mut self.extra {
                // Keeps the port, also if the hub could choose it.
                if let Some(host) = line.strip_prefix("http://") {
                    host.clone_into(address);
                }
                tracing::info!("Huxflux runs at {line}");
            }
            self.ready.send_replace(Some(line));
            *was_ready = true;
            ready.notify_one();
        }
        Ok(child.wait().await?)
    }
}
