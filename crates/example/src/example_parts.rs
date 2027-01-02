//! The hub and the machine as parts that can start again, as they do during an update.

use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};

use huxflux_hub::{Hub, Limits, Settings, built_in_deciders, built_in_ways};
use huxflux_kernel::Service;
use huxflux_pulls::CodeHosts;
use huxflux_runner::{Runner, Setup};
use huxflux_sandboxes::Kinds;
use huxflux_store::Clock;
use tokio::{sync::watch, task::JoinHandle, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{
    example_hosts::{ExampleSandboxes, Hosts},
    example_link,
    example_updates::Updating,
};

const TRY_AGAIN: Duration = Duration::from_millis(200);

/// Something that runs until it is told to stop.
pub(crate) struct Part {
    stop: CancellationToken,
    tasks: Vec<JoinHandle<anyhow::Result<()>>>,
}

impl Part {
    /// Returns once it has ended.
    pub(crate) async fn stop(&mut self) -> anyhow::Result<()> {
        self.stop.cancel();
        for task in self.tasks.drain(..) {
            task.await??;
        }
        Ok(())
    }
}

/// What the hub is made with each time.
pub(crate) struct HubParts {
    pub(crate) clock: Clock,
    pub(crate) hosts: Hosts,
    pub(crate) sandboxes: Arc<ExampleSandboxes>,
    pub(crate) updating: Option<Arc<Updating>>,
    /// Whether the machine can limit agents, as far as this computer can.
    pub(crate) has_limits: bool,
    /// Clients hear what agents do only after the story, because that comes at times of its own.
    pub(crate) tells_doing: watch::Sender<bool>,
}

impl HubParts {
    pub(crate) async fn start(
        &self,
        home: &Path,
        listen: SocketAddr,
        version: &str,
    ) -> anyhow::Result<(SocketAddr, Part)> {
        let settings = Settings { home: home.into(), listen, files: Limits::default() };
        let mut hub = Hub::open_with_clock(settings, self.clock.clone())
            .await?
            .with_code_hosts(CodeHosts::new(self.hosts.all()))
            .with_sandboxes(Kinds::new(vec![self.sandboxes.clone()]))
            .with_ways(built_in_ways(home).await?)
            .with_deciders(built_in_deciders()?)
            .with_doing_told(self.tells_doing.subscribe());
        if let Some(updating) = &self.updating {
            hub = hub.with_updates(updating.for_hub(version)?);
        }
        let (address, stop) = (hub.address(), CancellationToken::new());
        let tasks = vec![tokio::spawn(hub.run(stop.clone().cancelled_owned()))];
        Ok((address, Part { stop, tasks }))
    }
}

/// Connects again when the hub was away.
pub(crate) fn start_runner(setup: Setup, hub: SocketAddr, token: String) -> anyhow::Result<Part> {
    let stop = CancellationToken::new();
    let (runner, buffer) = Runner::open(setup)?;
    let mut tasks = vec![tokio::spawn(Box::new(buffer).run(stop.clone()))];
    let stopped = stop.clone();
    tasks.push(tokio::spawn(async move {
        let hub = hub.to_string();
        let connecting = async {
            loop {
                if let Err(error) = example_link::connect(&runner, &hub, &token).await {
                    tracing::debug!("the machine lost the hub: {error:#}");
                }
                sleep(TRY_AGAIN).await;
            }
        };
        tokio::select! { () = stopped.cancelled() => Ok(()), never = connecting => never }
    }));
    Ok(Part { stop, tasks })
}
