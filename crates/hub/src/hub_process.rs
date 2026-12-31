use std::{fs::File, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context;
use axum::serve::ListenerExt;
use huxflux_access::Attempts;
use huxflux_agents::{AgentsListener, UsageService, is_active};
use huxflux_artifacts::Views;
use huxflux_attention::AttentionService;
use huxflux_connections::{CallbacksService, ConnectionsService};
use huxflux_decisions::Deciders;
use huxflux_files::{Files, Limits};
use huxflux_importer::{Copies, ImporterService, Ports};
use huxflux_kernel::{Service, Supervisor};
use huxflux_machines::{Live, Timing, disconnect_all};
use huxflux_notifications::{NotificationsService, Ways};
use huxflux_placement::PlacementService;
use huxflux_plugins::{NoLimits, Plugins, PluginsService};
use huxflux_projects::ProjectsService;
use huxflux_pulls::{CodeHosts, PullsListener, PullsService};
use huxflux_remote::{Admitted, Remote};
use huxflux_sandboxes::{Kinds, SandboxesService};
use huxflux_store::{Store, StoreService};
use huxflux_tasks::TasksListener;
use huxflux_tools::{Tool, Tools, offer_tools};
use huxflux_trackers::{Trackers, TrackersService};
use huxflux_tunnel::Identity;
use huxflux_usage::UsageListener;
use huxflux_web::Web;
use huxflux_workspaces::{Rescue, Viewers};
use tokio::{net::TcpListener, sync::watch, time::sleep};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    hub_api::{self, Parts},
    hub_home,
    hub_plugin_sandbox::{Given, Supplies},
    hub_plugins::Added,
    hub_surroundings::Around,
    hub_upkeep::Upkeep,
};

/// How long each part gets to stop.
const GRACE: Duration = Duration::from_secs(10);

/// How long clients get to read what was already on its way. Must be shorter than `GRACE`.
const LAST_REPLIES: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct Settings {
    /// For the hub's own files.
    pub home: PathBuf,
    pub listen: SocketAddr,
    pub files: Limits,
}

/// Opened, and not serving yet. Requests that already arrive wait for `run`.
pub struct Hub {
    settings: Settings,
    address: SocketAddr,
    listener: TcpListener,
    store: Store,
    service: StoreService,
    files: Files,
    tools: Vec<Box<dyn Tool>>,
    parts: Parts,
    supplies: Supplies,
    reached_at: Option<Url>,
    _lock: File,
}

impl Hub {
    /// Blocks for a moment, so call it at the start.
    pub async fn open(settings: Settings) -> anyhow::Result<Self> {
        let lock = hub_home::claim(&settings.home).await?;
        let migrations = [
            huxflux_web::MIGRATIONS,
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_decisions::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_files::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_plugins::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            huxflux_usage::MIGRATIONS,
            huxflux_artifacts::MIGRATIONS,
            huxflux_pulls::MIGRATIONS,
            huxflux_tasks::MIGRATIONS,
            huxflux_trackers::MIGRATIONS,
            huxflux_projects::MIGRATIONS,
            huxflux_notifications::MIGRATIONS,
            huxflux_remote::MIGRATIONS,
            huxflux_connections::MIGRATIONS,
            huxflux_importer::MIGRATIONS,
        ];
        let (store, service) = Store::open(&settings.home.join("hub.db"), &migrations.concat())?;
        let files = Files::open(&settings.home.join("files"), settings.files)?;
        let listener = TcpListener::bind(settings.listen)
            .await
            .with_context(|| format!("listen on {}", settings.listen))?;
        let address = listener.local_addr()?;
        let attempts = Arc::new(Attempts::default());
        let failed = |error: huxflux_kernel::Error| anyhow::anyhow!("{error}");
        let key = hub_home::key(&settings.home, "remote-key", Identity::generate).await?;
        let remote = Remote::new(Identity::new(&key).map_err(failed)?, Arc::clone(&attempts));
        let folder = settings.home.join("plugins");
        let timing = huxflux_plugins::Timing::default();
        let plugins = Plugins::new(store.clone(), folder, Arc::new(NoLimits), timing);
        let parts = Parts {
            hosts: CodeHosts::default(),
            ways: Ways::default(),
            deciders: Deciders::default(),
            kinds: Kinds::default(),
            trackers: Trackers::default(),
            plugins,
            remote,
            attempts,
            live: Live::default(),
            views: Views::default(),
            copies: Copies { folder: settings.home.join("import"), ports: Ports::default() },
        };
        Ok(Self {
            settings,
            address,
            listener,
            store,
            service,
            tools: own_tools(&parts.live, &files),
            files,
            parts,
            supplies: Supplies::default(),
            reached_at: None,
            _lock: lock,
        })
    }

    /// Says which port it got if the settings left that open.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Offers more tools to agents, besides the hub's own.
    #[must_use]
    pub fn with_tools(mut self, tools: Vec<Box<dyn Tool>>) -> Self {
        self.tools.extend(tools);
        self
    }

    /// Where to look for the pull requests of agents.
    #[must_use]
    pub fn with_code_hosts(mut self, hosts: CodeHosts) -> Self {
        self.parts.hosts = hosts;
        self
    }

    /// How to notify the user's devices.
    #[must_use]
    pub fn with_ways(mut self, ways: Ways) -> Self {
        self.parts.ways = ways;
        self
    }

    /// Where issues can come from, once the user has connected one.
    #[must_use]
    pub fn with_trackers(mut self, trackers: Trackers) -> Self {
        self.parts.trackers = trackers;
        self
    }

    /// Who can choose between options, once the user has connected one.
    #[must_use]
    pub fn with_deciders(mut self, deciders: Deciders) -> Self {
        self.parts.deciders = deciders;
        self
    }

    /// Lets plugins run, with what holds their limits on this computer.
    #[must_use]
    pub fn with_plugins(mut self, limits: Arc<dyn huxflux_plugins::Limits>) -> Self {
        let folder = self.settings.home.join("plugins");
        self.parts.plugins =
            Plugins::new(self.store.clone(), folder, limits, huxflux_plugins::Timing::default());
        self
    }

    /// Which sandboxes it can make for agents.
    #[must_use]
    pub fn with_sandboxes(mut self, kinds: Kinds) -> Self {
        self.parts.kinds = kinds;
        self
    }

    /// For sandboxes at a cloud service. `address` is where they reach this hub, if that works without a relay.
    #[must_use]
    pub fn with_supplies(mut self, supplies: Supplies, address: Option<Url>) -> Self {
        (self.supplies, self.reached_at) = (supplies, address);
        self
    }

    pub async fn run(mut self, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
        let ((ways, more_ways), (hosts, more_hosts)) = (watch::channel(vec![]), watch::channel(vec![]));
        self.parts.ways = self.parts.ways.with_added(more_ways);
        self.parts.hosts = self.parts.hosts.with_added(more_hosts);
        let (sandboxes, more_kinds) = watch::channel(vec![]);
        self.parts.kinds = self.parts.kinds.with_added(more_kinds);
        let (store, remote) = (self.store.clone(), self.parts.remote.clone());
        let (live, max_bytes) = (self.parts.live.clone(), self.files.largest());
        let rescue = Rescue { store: store.clone(), live, max_bytes };
        let (mark, around) = (remote.mark(), Around { store, remote, rescue, address: self.reached_at });
        let plugins = self.parts.plugins.clone();
        let given = Given { plugins, supplies: self.supplies, mark, around: around.clone() };
        let (store, plugins) = (self.store.clone(), given.plugins.clone());
        let added = Added { store, plugins, ways, hosts, sandboxes, given };
        let api = Api {
            web: Web::new(self.store.clone()),
            home: self.settings.home,
            listener: self.listener,
            files: self.files.clone(),
            tools: Tools::new(self.tools, is_active)
                .map_err(|error| anyhow::anyhow!("{error}"))?
                .with_outside(Arc::new(self.parts.plugins.clone())),
            parts: self.parts.clone(),
        };
        let projects = ProjectsService { store: self.store.clone() };
        let usage = UsageService { store: self.store.clone() };
        let importer = ImporterService {
            store: self.store.clone(),
            hosts: self.parts.hosts.clone(),
            copies: self.parts.copies,
        };
        let pulls = PullsService { store: self.store.clone(), hosts: self.parts.hosts };
        let notifications = NotificationsService { store: self.store.clone(), ways: self.parts.ways };
        let placement = PlacementService { store: self.store.clone(), deciders: self.parts.deciders };
        let sandboxes =
            SandboxesService { store: self.store.clone(), kinds: self.parts.kinds, around: Arc::new(around) };
        let trackers = TrackersService(huxflux_trackers::Queue {
            store: self.store.clone(),
            trackers: self.parts.trackers,
        });
        let connections = ConnectionsService { store: self.store.clone() };
        let callbacks = CallbacksService::new(self.store.clone(), self.files.clone());
        let callbacks = callbacks.map_err(|error| anyhow::anyhow!("{error}"))?;
        let attention = AttentionService { store: self.store.clone() };
        Supervisor::new(GRACE)
            .with(self.service)
            .with(Upkeep { store: self.store, files: self.files })
            .with(pulls)
            .with(projects)
            .with(placement)
            .with(trackers)
            .with(attention)
            .with(connections)
            .with(callbacks)
            .with(notifications)
            .with(usage)
            .with(importer)
            .with(sandboxes)
            .with(PluginsService(self.parts.plugins))
            .with(added)
            .with(api)
            .run(stop)
            .await
    }
}

/// Machines elsewhere come through a relay only while they are the user's sandboxes.
const ADMITTED: Admitted =
    Admitted { machines: huxflux_sandboxes::admitted_machines, topic: huxflux_sandboxes::TOPIC };

fn own_tools(live: &Live, files: &Files) -> Vec<Box<dyn Tool>> {
    let mut tools = huxflux_tasks::tools(huxflux_projects::may_start);
    tools.extend(huxflux_artifacts::tools(live, files));
    tools.extend(huxflux_projects::tools());
    tools
}

struct Api {
    web: Web,
    home: PathBuf,
    listener: TcpListener,
    files: Files,
    tools: Tools,
    parts: Parts,
}

#[async_trait::async_trait]
impl Service for Api {
    fn name(&self) -> &'static str {
        "api"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let Self { web, home, listener, files, tools, parts } = *self;
        let tools = Arc::new(tools);
        let offered = Arc::clone(&tools);
        // Before any machine connects, because a turn that starts takes these with it.
        let offer = web.store.write(move |tx| offer_tools(tx, &offered)).await;
        offer.map_err(|error| anyhow::anyhow!("{error}"))?;
        web.store.write(disconnect_all).await.map_err(|error| anyhow::anyhow!("{error}"))?;
        web.store.write(Viewers::start).await.map_err(|error| anyhow::anyhow!("{error}"))?;
        hub_home::allow_this_computer(&web.store, &home).await?;
        let heard = PullsListener { first: AgentsListener::new(files.clone()), hosts: parts.hosts.clone() };
        let remote = parts.remote.clone();
        let routes = hub_api::routes(
            web.clone(),
            Arc::new(UsageListener(TasksListener(heard))),
            Timing::default(),
            tools,
            files,
            parts,
        );
        web.tasks.spawn(huxflux_remote::serve(web.clone(), remote, routes.clone(), ADMITTED));
        let (ending, tasks) = (web.stop.clone(), web.tasks.clone());
        let stopping = stop.clone();
        // Otherwise the end of a longer answer can wait 40 ms for the client to confirm its start.
        let listener = listener.tap_io(|connection| {
            connection.set_nodelay(true).ok();
        });
        let serving = axum::serve(listener, routes).with_graceful_shutdown(async move {
            stopping.cancelled().await;
            ending.cancel();
        });
        let too_long = async {
            stop.cancelled().await;
            sleep(LAST_REPLIES).await;
        };
        tokio::select! {
            result = serving => result?,
            () = too_long => tracing::warn!("some clients did not read their last replies"),
        }
        tasks.close();
        tasks.wait().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use huxflux_tools::Role;

    use super::*;

    fn described(role: Role) -> Vec<String> {
        let folder = tempfile::tempdir().unwrap();
        let files = Files::open(folder.path(), Limits::default()).unwrap();
        let tools = Tools::new(own_tools(&Live::default(), &files), is_active).unwrap();
        tools.definitions(role).map(|tool| tool.described().to_string()).collect()
    }

    /// Every conversation of every worker pays for these. A token is about four characters.
    #[test]
    fn the_tools_of_every_worker_cost_less_than_a_thousand_tokens() {
        for (role, most) in [(Role::Worker, 4000), (Role::Leader, 8000)] {
            let size: usize = described(role).iter().map(String::len).sum();
            assert!(size < most, "{role:?}: {size} characters");
        }
    }

    /// They come before everything else, so a model reads the whole conversation again if they vary.
    #[test]
    fn the_tools_are_the_same_in_every_conversation() {
        let (worker, leader) = (described(Role::Worker), described(Role::Leader));
        assert_eq!(described(Role::Worker), worker);
        assert_eq!(described(Role::Leader), leader);
        let shared: Vec<_> = leader.iter().filter(|tool| worker.contains(tool)).cloned().collect();
        assert_eq!(shared, worker, "a new leader keeps its tools as they were, in the same order");
    }
}
