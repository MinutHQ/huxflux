//! A preview while this device shows it.

use std::sync::Arc;

use huxflux_kernel::{Result, WorkspaceId};
use hyper::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::Semaphore, task::JoinSet, time::sleep};

use crate::{
    viewer_carry::{PAUSE, carry},
    viewer_hub::Hub,
    viewer_local::{LocalName, listen},
};

/// Browsers open up to six for pages, and one for each `WebSocket`. All of them fit into the connection to the hub.
const CONNECTIONS: usize = 100;

/// Which server to show, from the hub's list of processes.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub workspace: WorkspaceId,
    pub process: String,
    pub port: u16,
    pub name: LocalName,
}

/// Dropping it ends it on this device. `close` also ends it on the hub.
pub struct Shown {
    pub id: String,
    /// Where the pages are, such as `http://p3f8a1c22b.localhost:49213`.
    pub origin: String,
    hub: Hub,
    _serving: JoinSet<()>,
}

#[derive(Deserialize)]
struct Opened {
    preview: Preview,
    link: Link,
}

#[derive(Deserialize)]
struct Preview {
    id: String,
    origin: String,
}

#[derive(Deserialize)]
struct Link {
    url: String,
}

impl Hub {
    /// Returns the preview, and a link that lets one browser in.
    pub async fn show(&self, wanted: Wanted) -> Result<(Shown, String)> {
        let (port, listeners) = listen(self.used()).await?;
        let Wanted { workspace, process, port: server, name } = wanted;
        let address = (name == LocalName::Ip).then_some("127.0.0.1");
        let new = json!({
            "workspace": workspace, "process": process, "port": server,
            "reach": "device", "device_port": port, "address": address,
        });
        let Opened { preview, link } = self.ask(Method::POST, "/v1/previews", &new).await?;
        let path: Arc<str> = format!("/v1/previews/{}/connections", preview.id).into();
        let room = Arc::new(Semaphore::new(CONNECTIONS));
        let mut serving = JoinSet::new();
        for listener in listeners {
            let (hub, path, room) = (self.clone(), Arc::clone(&path), Arc::clone(&room));
            serving.spawn(async move {
                // Goes with the listener, so nothing of a preview stays open after it.
                let mut open = JoinSet::new();
                loop {
                    while open.try_join_next().is_some() {}
                    let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
                    let Ok((stream, _)) = listener.accept().await else {
                        sleep(PAUSE).await;
                        continue;
                    };
                    let (hub, path) = (hub.clone(), Arc::clone(&path));
                    open.spawn(async move {
                        carry(stream, &hub, &path).await;
                        drop(place);
                    });
                }
            });
        }
        let shown = Shown { id: preview.id, origin: preview.origin, hub: self.clone(), _serving: serving };
        Ok((shown, link.url))
    }
}

impl Shown {
    /// Lets one more browser in, for two minutes and once.
    pub async fn link(&self) -> Result<String> {
        let path = format!("/v1/previews/{}/links", self.id);
        Ok(self.hub.ask::<Link>(Method::POST, &path, &Value::Null).await?.url)
    }

    /// Fails if the hub can't be reached. It closes there when the workspace goes away.
    pub async fn close(self) -> Result<()> {
        self.hub.ask::<Value>(Method::DELETE, &format!("/v1/previews/{}", self.id), &Value::Null).await?;
        Ok(())
    }
}
