//! One connection of an app, from its first byte until it ends or its access is taken back.

use std::{sync::Arc, time::Duration};

use axum::Router;
use huxflux_access::CLIENT_REMOVED;
use huxflux_kernel::{ClientId, Result};
use huxflux_protocol::Event;
use huxflux_tunnel::{Bytes, PublicKey, accept};
use huxflux_web::Web;
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use tokio::{
    select,
    sync::broadcast::{Receiver, error::RecvError},
    time::sleep,
};

use crate::{remote_http::pairing_routes, remote_model::Remote, remote_queries::client_of};

/// How long an app without access can stay.
const TO_PAIR: Duration = Duration::from_mins(1);
const HEADERS: Duration = Duration::from_secs(20);

pub(crate) async fn serve_app(io: impl Bytes + 'static, web: Web, remote: Remote, api: Router) -> Result<()> {
    let (io, key) = accept(io, &remote.identity).await?;
    // Before the look, so that a removal in between is noticed.
    let mut events = web.store.subscribe();
    let known = web.store.read(move |connection| client_of(connection, key)).await?;
    let routes = if known.is_some() { api } else { pairing_routes(web.clone(), remote, key) };
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(HEADERS);
    // Without upgrades, which would go on after access was taken back.
    let serving = http.serve_connection(TokioIo::new(io), TowerToHyperService::new(routes));
    select! {
        result = serving => result.unwrap_or_else(|error| tracing::debug!("an app's connection ended: {error}")),
        () = removed(&mut events, &web, key, known), if known.is_some() => {}
        () = sleep(TO_PAIR), if known.is_none() => {}
    }
    Ok(())
}

/// Returns once the app may no longer use the hub.
async fn removed(events: &mut Receiver<Arc<Event>>, web: &Web, key: PublicKey, client: Option<ClientId>) {
    loop {
        match events.recv().await {
            Ok(event) if event.kind != CLIENT_REMOVED => continue,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
        // If it can't be read, access ends too.
        if web.store.read(move |connection| client_of(connection, key)).await.ok().flatten() != client {
            return;
        }
    }
}
