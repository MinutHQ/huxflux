use std::{env::current_exe, process::Stdio, time::Duration};

use anyhow::{Context, bail};
use huxflux_kernel::{Retry, Service, Supervisor};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::watch,
    time::{Instant, sleep},
};
use tokio_util::sync::CancellationToken;

use crate::{cli_log::Log, cli_settings::Settings};

/// How long each process gets to stop. Longer than what its own parts get.
pub(crate) const GRACE: Duration = Duration::from_secs(25);

/// Runs the hub and a runner as two processes, so that agents continue when the hub is restarted.
pub(crate) async fn start(
    settings: &Settings,
    level: &str,
    log: Option<Log>,
    stop: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let program = current_exe()?;
    let common = |command: &str| {
        let home = settings.home.to_string_lossy().into_owned();
        [command, "--has-parent", "--home", &home, "--log", level].map(ToOwned::to_owned).to_vec()
    };
    let (address, hub_ready) = watch::channel(None);
    let hub = Kept {
        name: "hub",
        program: program.clone(),
        arguments: common("hub"),
        extra: Extra::Listen(settings.listen.to_string()),
        ready: address,
        log: log.clone(),
    };
    let runner = Kept {
        name: "runner",
        program,
        arguments: common("runner"),
        extra: Extra::Hub(hub_ready),
        ready: watch::channel(None).0,
        log,
    };
    // The runner stops first, so that the hub hears how its turns ended.
    Supervisor::new(GRACE).with(hub).with(runner).run(stop).await
}

/// A process that is started again whenever it ends.
struct Kept {
    name: &'static str,
    program: std::path::PathBuf,
    arguments: Vec<String>,
    extra: Extra,
    /// Gets the line that the process prints when it is ready.
    ready: watch::Sender<Option<String>>,
    /// Gets what the process says. Otherwise that goes where this one's goes.
    log: Option<Log>,
}

enum Extra {
    Listen(String),
    Hub(watch::Receiver<Option<String>>),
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
            let mut child = self.spawn(&extra?)?;
            let output = child.stdout.take().context("no output")?;
            // Taken, because waiting for a process closes its input, which tells it to stop.
            let input = child.stdin.take();
            let started = Instant::now();
            let ended = tokio::select! {
                () = stop.cancelled() => None,
                ended = self.watch(&mut child, output) => Some(ended?),
            };
            let Some(status) = ended else {
                // It stops when its input ends. If it doesn't, dropping it ends it.
                drop(input);
                child.wait().await?;
                return Ok(());
            };
            if self.ready.borrow().is_none() {
                bail!("could not start: {status}");
            }
            tracing::error!("the {} ended unexpectedly and is started again: {status}", self.name);
            if stop.run_until_cancelled(sleep(retry.after(started.elapsed()))).await.is_none() {
                return Ok(());
            }
        }
    }
}

impl Kept {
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

    fn spawn(&self, extra: &[String; 2]) -> anyhow::Result<Child> {
        let mut command = Command::new(&self.program);
        command.args(&self.arguments).args(extra).stdin(Stdio::piped()).stdout(Stdio::piped());
        command.kill_on_drop(true);
        if self.log.is_some() {
            command.stderr(Stdio::piped());
        }
        // Otherwise Ctrl+C in a terminal would reach all processes at once, in no order.
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn().with_context(|| format!("start the {}", self.name))?;
        if let (Some(log), Some(problems)) = (self.log.clone(), child.stderr.take()) {
            tokio::spawn(log.take(problems));
        }
        Ok(child)
    }

    async fn watch(
        &mut self,
        child: &mut Child,
        output: ChildStdout,
    ) -> anyhow::Result<std::process::ExitStatus> {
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
        }
        Ok(child.wait().await?)
    }
}
