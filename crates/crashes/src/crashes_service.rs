//! Collects the reports about what runs on the hub's own computer.

use std::sync::Arc;

use huxflux_blackbox::Crash;
use huxflux_kernel::{Result, Service};
use huxflux_plugins::PluginFailure;
use huxflux_protocol::{CrashEnd, CrashReport, CrashedPart};
use huxflux_store::Store;
use tokio::{
    sync::{
        Notify,
        broadcast::{self, error::RecvError},
    },
    task::spawn_blocking,
};
use tokio_util::sync::CancellationToken;

use crate::{commands::save_crash::save_crash, crashes_model::Here, crashes_store};

pub struct CrashesService {
    pub store: Store,
    pub here: Here,
    /// The process that starts the hub and the runner again saved another one.
    pub saved: Arc<Notify>,
    pub plugins: broadcast::Receiver<PluginFailure>,
}

#[async_trait::async_trait]
impl Service for CrashesService {
    fn name(&self) -> &'static str {
        "crashes"
    }

    async fn run(mut self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        note(self.collect().await);
        loop {
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = self.saved.notified() => note(self.collect().await),
                failure = self.plugins.recv() => match failure {
                    Ok(failure) => note(self.plugin_failed(failure).await),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => {
                        stop.cancelled().await;
                        return Ok(());
                    }
                },
            }
        }
    }
}

/// A report that is missing must not end the hub.
fn note(result: Result<()>) {
    if let Err(error) = result {
        tracing::error!("saving a report about a crash failed: {error}");
    }
}

impl CrashesService {
    /// What was saved while the hub was away.
    async fn collect(&self) -> Result<()> {
        let blackbox = self.here.blackbox.clone();
        let found = spawn_blocking(move || blackbox.reports()).await?;
        for report in found.into_iter().rev() {
            self.save(report).await?;
        }
        Ok(())
    }

    async fn save(&self, report: CrashReport) -> Result<()> {
        let here = self.here.clone();
        let report = self.store.read(move |connection| {
            let is_known = crashes_store::is_known(connection, report.id)?;
            Ok((!is_known).then_some((here.clean(report.clone(), connection), report)))
        });
        let Some((report, before)) = report.await? else { return Ok(()) };
        if report != before {
            let (blackbox, report) = (self.here.blackbox.clone(), report.clone());
            spawn_blocking(move || blackbox.save(&report)).await??;
        }
        self.store.write(move |tx| save_crash(tx, None, report)).await
    }

    async fn plugin_failed(&self, PluginFailure { plugin, problem }: PluginFailure) -> Result<()> {
        let (here, at_ms) = (self.here.clone(), self.store.clock.now().as_millisecond());
        let secrets = self.store.read(move |connection| (here.secrets)(connection)).await;
        let blackbox = self.here.blackbox.clone();
        let report = spawn_blocking(move || {
            let mut lines = problem.lines().map(ToOwned::to_owned);
            let mut ended = CrashEnd { text: lines.next().unwrap_or_default(), ..CrashEnd::default() };
            let secrets = secrets.unwrap_or_else(|error| {
                tracing::warn!("a report about a plugin is kept without what it wrote: {error}");
                lines = "".lines().map(ToOwned::to_owned);
                ended.text = "The plugin failed.".into();
                Vec::new()
            });
            let (part, process) = (CrashedPart::Plugin, None);
            let crash =
                Crash { part, plugin: Some(plugin.to_string()), at_ms, ended, process, log: lines.collect() };
            let report = blackbox.report(crash, &secrets);
            if let Err(error) = blackbox.save(&report) {
                tracing::warn!("a report about a crash can't be saved as a file: {error}");
            }
            report
        });
        let report = report.await?;
        self.store.write(move |tx| save_crash(tx, None, report)).await
    }
}
