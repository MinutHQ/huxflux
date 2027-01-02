//! Reaches a hub through a relay as if it was on this computer, so that nothing else has to know about it.

use std::sync::Arc;

use anyhow::Context;
use huxflux_tunnel::{App, Identity, WayToHub};
use reqwest::{Client, redirect::Policy};
use tokio::{io::copy_bidirectional, net::TcpListener, task::JoinSet};
use url::Url;

/// Returns where the hub is on this computer from now on, for as long as `tasks` are kept.
pub(crate) async fn forward(way: WayToHub, tasks: &mut JoinSet<()>) -> anyhow::Result<Url> {
    let failed = |error: huxflux_kernel::Error| anyhow::anyhow!("{error}");
    // The hub knows this machine by its token, so a new key each time does no harm.
    let identity = Identity::new(&Identity::generate().map_err(failed)?).map_err(failed)?;
    let http = Client::builder().redirect(Policy::none()).build()?;
    let WayToHub { relay, hub, key, pass } = way;
    let app = App { http, relay, hub, key, identity, session: None, pass };
    let listener = TcpListener::bind("127.0.0.1:0").await.context("open a way to the relay")?;
    let here = format!("http://{}/", listener.local_addr()?).parse()?;
    tasks.spawn(accept(listener, Arc::new(app)));
    Ok(here)
}

async fn accept(listener: TcpListener, app: Arc<App>) {
    let mut connections = JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let Ok((mut near, _)) = listener.accept().await else {
            // Such as too many open files, which passes.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            continue;
        };
        near.set_nodelay(true).ok();
        let app = Arc::clone(&app);
        connections.spawn(async move {
            match app.connect().await {
                Ok(mut far) => _ = copy_bidirectional(&mut near, &mut far).await,
                Err(error) => tracing::warn!("the hub can't be reached through its relay: {error}"),
            }
        });
    }
}
