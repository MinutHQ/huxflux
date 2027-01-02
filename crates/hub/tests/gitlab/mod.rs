//! The plugin for GitLab, as its real program, against a GitLab on this computer.

mod answers;
mod day;
mod faults;
mod merges;
mod merging;
mod only_gitlab;
mod server;

use std::{collections::BTreeMap, path::Path, sync::Arc, time::Duration};

use huxflux_hostkit::{Fault, Place, code_host_suite};
use huxflux_hub::PluginHost;
use huxflux_kernel::{ApiKey, MachineId, Result, Service};
use huxflux_machines::Listener;
use huxflux_plugins::{
    Approval, Limited, Limits, PluginChange, PluginId, Plugins, PluginsService, Start, Timing, add_plugin,
    approve_plugin, change_plugin, plugin, plugins_on,
};
use huxflux_policy::Caller;
use huxflux_protocol::RunnerEvent;
use huxflux_pulls::{CodeHost, Details};
use huxflux_store::{Clock, Tx};
use server::{Server, TOKEN};
use tempfile::TempDir;
use tokio_util::sync::{CancellationToken, DropGuard};

struct Nothing;

impl Listener for Nothing {
    fn received(&self, _: &mut Tx<'_>, _: MachineId, _: &RunnerEvent) -> Result<()> {
        Ok(())
    }
}

/// Starts programs as they are. The tests of the command show that the limits fit.
struct Free;

#[async_trait::async_trait]
impl Limits for Free {
    async fn limit(&self, start: Start) -> Result<Limited> {
        let mut environment = start.environment;
        environment.insert("PATH".into(), std::env::var("PATH").unwrap());
        let mut command = start.command.into_iter();
        let program = command.next().unwrap().into();
        Ok(Limited { program, arguments: command.collect(), environment, keep: Box::new(()) })
    }
}

/// A GitLab, and the plugin that asks it.
struct Asked {
    server: Server,
    host: Arc<PluginHost>,
    _place: TempDir,
    _stop: DropGuard,
}

async fn place() -> Asked {
    let server = Server::start(Clock::stopped_at("2026-01-05T08:00:00Z".parse().unwrap())).await;
    let place = tempfile::tempdir().unwrap();
    let hub = huxflux_testkit::hub(
        &[huxflux_policy::MIGRATIONS, huxflux_tools::MIGRATIONS, huxflux_plugins::MIGRATIONS],
        Nothing,
    );
    let folder = place.path().join("plugins");
    let plugins = Plugins::new(hub.store.clone(), folder, Arc::new(Free), Timing::default());
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples/gitlab");
    let new = plugins.copy(from.to_str().unwrap().into()).await.unwrap().new.clone();

    let key = ApiKey::try_from(TOKEN.to_owned()).unwrap();
    let change = PluginChange {
        address: Some(server.address.parse().unwrap()),
        secrets: BTreeMap::from([("GITLAB_TOKEN".into(), Some(key))]),
        ..PluginChange::default()
    };
    let id: PluginId = "huxflux.gitlab".parse().unwrap();
    let (approval, own) = (Approval { copy: new.copy.clone(), audience: None }, id.clone());
    hub.write(move |tx| {
        add_plugin(tx, Caller::User, new)?;
        change_plugin(tx, Caller::User, &own, &change)?;
        approve_plugin(tx, Caller::User, &own, &approval)
    })
    .await
    .unwrap();

    let mut events = hub.store.subscribe();
    let stop = CancellationToken::new();
    tokio::spawn(Box::new(PluginsService(plugins.clone())).run(stop.clone()));
    let is_running = async || {
        let id = id.clone();
        hub.store.read(move |connection| plugin(connection, &id)).await.unwrap().is_running
    };
    let running = async {
        while !is_running().await {
            events.recv().await.ok();
        }
    };
    tokio::time::timeout(Duration::from_secs(20), running).await.expect("the plugin should start");
    let on = hub.store.read(plugins_on).await.unwrap();
    let host = Arc::new(PluginHost::new(on.first().unwrap(), &plugins).unwrap());
    Asked { server, host, _place: place, _stop: stop.drop_guard() }
}

code_host_suite!(place);

impl Place for Asked {
    fn host(&self) -> &dyn CodeHost {
        self.host.as_ref()
    }

    fn add(&self, repository: &str, parent: Option<&str>) {
        self.server.add(repository, parent);
    }

    fn rename(&self, from: &str, to: &str) {
        self.server.rename(from, to);
    }

    fn put(&self, repository: &str, pull: Details) {
        self.server.put(repository, pull);
    }

    /// What even the owner of a project can't go past in GitLab, except for a merge train.
    fn make_administrator(&self, _: &str) {}

    fn merges(&self) -> usize {
        self.server.merged().len()
    }

    fn asked_reviewers(&self) -> Vec<String> {
        self.server.asked_reviewers()
    }

    fn fail(&self, after: usize, fault: Fault) {
        self.server.fail(after, fault);
    }

    fn requests(&self) -> usize {
        self.server.requests().len()
    }

    fn now_ms(&self) -> i64 {
        self.server.clock.now().as_millisecond()
    }

    fn pass(&self, time: Duration) {
        self.server.clock.advance(time);
    }

    /// The plugin has a clock of its own.
    fn asked_at_ms(&self) -> i64 {
        jiff::Timestamp::now().as_millisecond()
    }
}
