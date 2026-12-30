use std::{fs::File, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context;
use huxflux_agents::AgentsListener;
use huxflux_kernel::{Service, Supervisor};
use huxflux_machines::{Timing, disconnect_all};
use huxflux_store::{Store, StoreService};
use huxflux_web::Web;
use tokio::{net::TcpListener, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{hub_api, hub_home, hub_upkeep::Upkeep};

/// How long each part gets to stop.
const GRACE: Duration = Duration::from_secs(10);

/// How long clients get to read what was already on its way. Must be shorter than `GRACE`.
const LAST_REPLIES: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct Settings {
    /// For the hub's own files.
    pub home: PathBuf,
    pub listen: SocketAddr,
}

/// Opened, and not serving yet. Requests that already arrive wait for `run`.
pub struct Hub {
    settings: Settings,
    address: SocketAddr,
    listener: TcpListener,
    store: Store,
    service: StoreService,
    _lock: File,
}

impl Hub {
    /// Blocks for a moment, so call it at the start.
    pub async fn open(settings: Settings) -> anyhow::Result<Self> {
        let lock = hub_home::claim(&settings.home)?;
        let migrations = [
            huxflux_web::MIGRATIONS,
            huxflux_policy::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
        ];
        let (store, service) = Store::open(&settings.home.join("hub.db"), &migrations.concat())?;
        let listener = TcpListener::bind(settings.listen)
            .await
            .with_context(|| format!("listen on {}", settings.listen))?;
        let address = listener.local_addr()?;
        Ok(Self { settings, address, listener, store, service, _lock: lock })
    }

    /// Says which port it got if the settings left that open.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub async fn run(self, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
        let api =
            Api { web: Web::new(self.store.clone()), home: self.settings.home, listener: self.listener };
        Supervisor::new(GRACE).with(self.service).with(Upkeep(self.store)).with(api).run(stop).await
    }
}

struct Api {
    web: Web,
    home: PathBuf,
    listener: TcpListener,
}

#[async_trait::async_trait]
impl Service for Api {
    fn name(&self) -> &'static str {
        "api"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let Self { web, home, listener } = *self;
        web.store.write(disconnect_all).await.map_err(|error| anyhow::anyhow!("{error}"))?;
        hub_home::allow_this_computer(&web.store, &home).await?;
        let routes = hub_api::routes(web.clone(), Arc::new(AgentsListener), Timing::default());
        let (ending, tasks) = (web.stop.clone(), web.tasks.clone());
        let stopping = stop.clone();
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
