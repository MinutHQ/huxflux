//! Hands on what plugins add to the features that use it.

use std::sync::Arc;

use huxflux_kernel::{Result, Service};
use huxflux_machines::offer_harnesses;
use huxflux_notifications::Way;
use huxflux_plugins::{Manifest, Plugins, TOPIC, plugins_on};
use huxflux_pulls::CodeHost;
use huxflux_sandboxes::SandboxKind;
use huxflux_store::Store;
use serde_json::Value;
use tokio::sync::{broadcast::error::RecvError, watch};
use tokio_util::sync::CancellationToken;

use crate::{
    hub_plugin_host::PluginHost,
    hub_plugin_sandbox::{Given, PluginSandbox},
    hub_plugin_way::PluginWay,
};

pub(crate) struct Added {
    pub(crate) store: Store,
    pub(crate) plugins: Plugins,
    pub(crate) ways: watch::Sender<Vec<Arc<dyn Way>>>,
    pub(crate) hosts: watch::Sender<Vec<Arc<dyn CodeHost>>>,
    pub(crate) sandboxes: watch::Sender<Vec<Arc<dyn SandboxKind>>>,
    pub(crate) given: Given,
}

impl Added {
    async fn hand_on(&self, last: &mut Option<Vec<Manifest>>) -> Result<()> {
        let on = self.store.read(plugins_on).await?;
        let harnesses = on.iter().flat_map(|one| one.harnesses.iter().cloned().map(Value::Object)).collect();
        self.store.write(move |tx| offer_harnesses(tx, harnesses)).await?;
        // Every start of a plugin is an event, but changes none of this.
        if last.as_ref() == Some(&on) {
            return Ok(());
        }
        let ways = on.iter().filter_map(|one| PluginWay::new(one, &self.plugins));
        self.ways.send_replace(ways.map(|way| Arc::new(way) as Arc<dyn Way>).collect());
        let hosts = on.iter().filter_map(|one| PluginHost::new(one, &self.plugins));
        self.hosts.send_replace(hosts.map(|host| Arc::new(host) as Arc<dyn CodeHost>).collect());
        let kinds = on.iter().filter_map(|one| PluginSandbox::new(one, &self.given));
        // Also if there is none: until then, nobody can say that a sandbox has lost its plugin.
        self.sandboxes.send_replace(kinds.map(|kind| Arc::new(kind) as Arc<dyn SandboxKind>).collect());
        *last = Some(on);
        Ok(())
    }
}

#[async_trait::async_trait]
impl Service for Added {
    fn name(&self) -> &'static str {
        "added by plugins"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        let (mut last, mut is_new) = (None, true);
        while !stop.is_cancelled() {
            if is_new && let Err(error) = self.hand_on(&mut last).await {
                tracing::error!("handing on what plugins add failed: {error}");
            }
            is_new = tokio::select! {
                () = stop.cancelled() => false,
                event = events.recv() => match event {
                    Ok(event) => event.topic.starts_with(TOPIC) || event.kind == "machine.connected",
                    Err(RecvError::Lagged(_)) => true,
                    Err(RecvError::Closed) => {
                        stop.cancelled().await;
                        false
                    }
                },
            };
        }
        Ok(())
    }
}
