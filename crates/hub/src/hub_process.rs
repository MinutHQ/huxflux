use std::{
    fs::File,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::Context;
use axum::serve::ListenerExt;
use huxflux_access::Attempts;
use huxflux_agents::{AgentsListener, DoingService, UsageService, is_active};
use huxflux_artifacts::Views;
use huxflux_attention::AttentionService;
use huxflux_blackbox::Blackbox;
use huxflux_connections::{CallbacksService, ConnectService, ConnectionsService, Outbound};
use huxflux_crashes::{CrashesListener, CrashesService, Here};
use huxflux_decisions::Deciders;
use huxflux_editing::{Editing, EditingService};
use huxflux_exchange::{Exchange, ExchangeService};
use huxflux_files::{Files, Limits};
use huxflux_importer::{ChatsService, Copies, ImporterService, Ports};
use huxflux_kernel::{Service, Supervisor};
use huxflux_machines::{Live, Timing, disconnect_all};
use huxflux_notifications::{Away, Lookers, NotificationsService, Ways};
use huxflux_placement::PlacementService;
use huxflux_plugins::{NoLimits, Plugins, PluginsService};
use huxflux_previews::{OnMachines, Previews, PreviewsService};
use huxflux_projects::ProjectsService;
use huxflux_pulls::{CodeHosts, PullsListener, PullsService};
use huxflux_releases::{Programs, running};
use huxflux_remote::{Admitted, Remote};
use huxflux_sandboxes::{Kinds, SandboxesService};
use huxflux_store::{Clock, Store, StoreService};
use huxflux_tasks::TasksListener;
use huxflux_tools::{Tool, Tools, offer_tools};
use huxflux_tunnel::Identity;
use huxflux_updates::{Updates, UpdatesService, Ways as UpdateWays};
use huxflux_usage::UsageListener;
use huxflux_web::Web;
use huxflux_workspaces::{Rescue, Viewers};
use tokio::{
    net::TcpListener,
    sync::{Notify, watch},
    time::sleep,
};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    hub_api::{self, Parts},
    hub_away::FromAway,
    hub_crashes::{self, AlarmService},
    hub_database, hub_home,
    hub_plugin_sandbox::{Given, Supplies},
    hub_plugins::Added,
    hub_surroundings::Around,
    hub_tools::own_tools,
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
    web: Web,
    service: StoreService,
    files: Files,
    tools: Vec<Box<dyn Tool>>,
    parts: Parts,
    supplies: Supplies,
    reached_at: Option<Url>,
    /// Another process saved a report about a crash.
    crash_saved: Arc<Notify>,
    _lock: File,
}

impl Hub {
    /// Blocks for a moment, so call it at the start.
    pub async fn open(settings: Settings) -> anyhow::Result<Self> {
        Self::open_with_clock(settings, Clock::default()).await
    }

    /// For examples and tests that play a whole day in seconds.
    pub async fn open_with_clock(settings: Settings, clock: Clock) -> anyhow::Result<Self> {
        let lock = hub_home::claim(&settings.home).await?;
        let file = hub_database::file(&settings.home);
        let (store, service) = Store::open_with_clock(&file, &hub_database::migrations(), clock)?;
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
        let live = Live::default();
        let web = Web::new(store.clone());
        let parts = Parts {
            hosts: CodeHosts::default(),
            ways: Ways::default(),
            deciders: Deciders::default(),
            kinds: Kinds::default(),
            plugins,
            remote,
            attempts,
            previews: Previews::new(Arc::new(OnMachines(live.clone()))),
            live,
            views: Views::default(),
            exchange: Exchange::new(web.clone(), files.clone()).map_err(failed)?,
            outbound: Outbound::new().map_err(failed)?,
            editing: Editing::new(store.clone(), files.clone()),
            here: hub_crashes::here(&settings.home),
            copies: Copies { folder: settings.home.join("import"), ports: Ports::default() },
            lookers: Lookers::default(),
            updates: no_updates(&settings.home),
            tells_doing: watch::channel(true).1,
        };
        Ok(Self {
            settings,
            address,
            listener,
            store,
            web,
            service,
            tools: own_tools(&parts.live, &files, &parts.exchange),
            files,
            parts,
            supplies: Supplies::default(),
            reached_at: None,
            crash_saved: Arc::default(),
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

    /// Where reports about crashes on this computer are, and the log. `saved` says that there is another report.
    #[must_use]
    pub fn with_crashes(mut self, blackbox: Blackbox, log: Option<PathBuf>, saved: Arc<Notify>) -> Self {
        self.parts.here = Here { blackbox, log, ..self.parts.here };
        self.crash_saved = saved;
        self
    }

    /// How this hub and its machines get other versions.
    #[must_use]
    pub fn with_updates(mut self, updates: Updates) -> Self {
        self.parts.updates = updates;
        self
    }

    /// Clients hear what agents do now only while this is true. That comes at times of its own, which a story can't have.
    #[must_use]
    pub fn with_doing_told(mut self, when: watch::Receiver<bool>) -> Self {
        self.parts.tells_doing = when;
        self
    }

    fn importer(&self) -> ImporterService {
        let (hosts, copies) = (self.parts.hosts.clone(), self.parts.copies.clone());
        ImporterService { store: self.store.clone(), hosts, copies }
    }

    pub async fn run(mut self, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
        let ((ways, more_ways), (hosts, more_hosts)) = (watch::channel(vec![]), watch::channel(vec![]));
        self.parts.ways = self.parts.ways.with_added(more_ways);
        let all_hosts = self.parts.hosts.with_added(more_hosts);
        self.parts.hosts = all_hosts.with_after_merge(huxflux_tasks::accept_merged);
        let (sandboxes, more_kinds) = watch::channel(vec![]);
        self.parts.kinds = self.parts.kinds.with_added(more_kinds);
        let (store, remote) = (self.store.clone(), self.parts.remote.clone());
        let importer = self.importer();
        let (live, max_bytes) = (self.parts.live.clone(), self.files.largest());
        let rescue = Rescue { store: store.clone(), live, max_bytes };
        let (mark, around) = (remote.mark(), Around { store, remote, rescue, address: self.reached_at });
        let plugins = self.parts.plugins.clone();
        let given = Given { plugins, supplies: self.supplies, mark, around: around.clone() };
        let (store, plugins) = (self.store.clone(), given.plugins.clone());
        let added = Added { store, plugins, ways, hosts, sandboxes, given };
        let (store, here, plugins) =
            (self.store.clone(), self.parts.here.clone(), self.parts.plugins.failures());
        let crashes = CrashesService { store, here, saved: self.crash_saved, plugins };
        let alarm = AlarmService { store: self.store.clone(), home: self.settings.home.clone() };
        let api = Api {
            web: self.web,
            home: self.settings.home,
            listener: self.listener,
            files: self.files.clone(),
            tools: Tools::new(self.tools, is_active)
                .map_err(|error| anyhow::anyhow!("{error}"))?
                .with_outside(Arc::new(self.parts.plugins.clone())),
            parts: self.parts.clone(),
        };
        let previews = PreviewsService { store: self.store.clone(), previews: self.parts.previews.clone() };
        let (usage, store) = (UsageService { store: self.store.clone() }, self.store.clone());
        let doing = DoingService { store, is_on: self.parts.tells_doing };
        let chats = ChatsService { store: self.store.clone(), live: self.parts.live.clone() };
        let pulls = PullsService { store: self.store.clone(), hosts: self.parts.hosts };
        let notifications = NotificationsService {
            store: self.store.clone(),
            ways: self.parts.ways,
            lookers: self.parts.lookers,
        };
        let placement = PlacementService { store: self.store.clone(), deciders: self.parts.deciders };
        let sandboxes =
            SandboxesService { store: self.store.clone(), kinds: self.parts.kinds, around: Arc::new(around) };
        let exchange = ExchangeService(self.parts.exchange.clone());
        let editing = EditingService(self.parts.editing.clone());
        let callbacks = CallbacksService::new(self.store.clone(), self.files.clone(), self.parts.outbound);
        let updates = UpdatesService {
            store: self.store.clone(),
            live: self.parts.live.clone(),
            updates: self.parts.updates.clone(),
            not_before_ms: 0,
        };
        Supervisor::new(GRACE)
            .with(self.service)
            .with(Upkeep { store: self.store.clone(), files: self.files })
            .with(pulls)
            .with(ProjectsService { store: self.store.clone() })
            .with(placement)
            .with(AttentionService { store: self.store.clone() })
            .with(ConnectionsService { store: self.store.clone() })
            .with(callbacks)
            .with(ConnectService(self.store.clone()))
            .with(exchange)
            .with(editing)
            .with(crashes)
            .with(notifications)
            .with(alarm)
            .with(usage)
            .with(doing)
            .with(previews)
            .with(importer)
            .with(chats)
            .with(sandboxes)
            .with(updates)
            .with(PluginsService(self.parts.plugins))
            .with(added)
            .with(api)
            .run(stop)
            .await
    }
}

/// Until the program says how.
fn no_updates(home: &Path) -> Updates {
    Updates::new(UpdateWays {
        version: running(),
        source: None,
        programs: Programs::new(home),
        cannot: Some("This hub can't update itself.".into()),
        order: Arc::new(|_| ()),
    })
}

/// Machines elsewhere come through a relay only while they are the user's sandboxes.
const ADMITTED: Admitted =
    Admitted { machines: huxflux_sandboxes::admitted_machines, topic: huxflux_sandboxes::TOPIC };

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
        // After the token, because a program that finds the address needs both.
        hub_home::tell_address(&home, listener.local_addr()?).await?;
        let heard = PullsListener { first: AgentsListener::new(files.clone()), hosts: parts.hosts.clone() };
        let heard = CrashesListener { first: UsageListener(TasksListener(heard)), here: parts.here.clone() };
        let remote = parts.remote.clone();
        let computer = gethostname::gethostname().to_string_lossy().into_owned();
        let last_words = Arc::new(FromAway(Away::new(web.store.clone(), parts.ways.clone(), computer)));
        let routes = hub_api::routes(web.clone(), Arc::new(heard), Timing::default(), tools, files, parts);
        web.tasks.spawn(huxflux_remote::serve(web.clone(), remote, routes.clone(), ADMITTED, last_words));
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
        tokio::fs::remove_file(hub_home::address_file(&home)).await.ok();
        tasks.close();
        tasks.wait().await;
        Ok(())
    }
}
