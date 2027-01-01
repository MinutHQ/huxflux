//! A real hub on a free port, and a client that uses only HTTP.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

use huxflux_hub::{Hub, Limits, Settings, built_in_deciders, built_in_ways, local_token_file};
use huxflux_testkit::{Client, copy_kept, keep};
use reqwest::Method;
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};

pub(crate) const SOON: Duration = Duration::from_secs(10);

pub(crate) struct Running {
    pub(crate) url: String,
    stop: oneshot::Sender<()>,
    ended: JoinHandle<anyhow::Result<()>>,
}

pub(crate) async fn start(home: PathBuf) -> Running {
    let listen = SocketAddr::from(([127, 0, 0, 1], 0));
    let settings = Settings { home: home.clone(), listen, files: Limits::default() };
    let database = home.join("hub.db");
    if !database.exists() && !copy_kept("hub", &database) {
        drop(Hub::open(settings.clone()).await.unwrap());
        keep("hub", &database);
    }
    let hub = Hub::open(settings).await.unwrap().with_ways(built_in_ways(&home).await.unwrap());
    running(hub.with_deciders(built_in_deciders().unwrap()))
}

pub(crate) fn running(hub: Hub) -> Running {
    let url = format!("http://{}", hub.address());
    let (stop, stopped) = oneshot::channel();
    let ended = tokio::spawn(hub.run(async { stopped.await.unwrap() }));
    Running { url, stop, ended }
}

impl Running {
    pub(crate) async fn end(self) {
        self.stop.send(()).unwrap();
        timeout(SOON, self.ended).await.expect("the hub should stop").unwrap().unwrap();
    }
}

pub(crate) struct Home {
    pub(crate) folder: TempDir,
    pub(crate) hub: Running,
    /// Has the token that the hub made for this computer.
    pub(crate) client: Client,
}

pub(crate) async fn hub() -> Home {
    let folder = TempDir::new().unwrap();
    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    Home { folder, hub, client }
}

pub(crate) async fn local_client(hub: &Running, folder: &TempDir) -> Client {
    // Answered only once the token is there.
    Client::new(&hub.url, None).request(Method::GET, "/v1/health").send().await.unwrap();
    let token = tokio::fs::read_to_string(local_token_file(folder.path())).await.unwrap();
    Client::new(&hub.url, Some(token))
}
