//! One connection of an app, from its first byte until it ends or its access is taken back.

use std::{future::pending, sync::Arc, time::Duration};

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
    io::{AsyncWriteExt, DuplexStream, copy, duplex, split},
    join, select,
    sync::{
        Notify,
        broadcast::{Receiver, error::RecvError},
    },
    time::timeout,
};

use crate::{
    remote_http::pairing_routes, remote_machines::machine_routes, remote_model::Remote,
    remote_queries::client_of,
};

/// How long anyone can stay who has shown neither a known key nor a token.
const TO_PAIR: Duration = Duration::from_mins(1);
const HEADERS: Duration = Duration::from_secs(20);
const BUFFER: usize = 64 * 1024;

pub(crate) async fn serve_app(io: impl Bytes + 'static, web: Web, remote: Remote, api: Router) -> Result<()> {
    let (io, key) = accept(io, &remote.identity).await?;
    // Before the look, so that a removal in between is noticed.
    let mut events = web.store.subscribe();
    let known = web.store.read(move |connection| client_of(connection, key)).await?;
    if known.is_none() {
        serve_stranger(io, pairing_routes(web.clone(), remote, key), machine_routes(web, &api)).await;
        return Ok(());
    }
    // Without upgrades, which would go on after access was taken back.
    let serving = http().serve_connection(TokioIo::new(io), TowerToHyperService::new(api));
    select! {
        result = serving => result.unwrap_or_else(|error| tracing::debug!("an app's connection ended: {error}")),
        () = removed(&mut events, &web, key, known) => {}
    }
    Ok(())
}

pub(crate) fn http() -> http1::Builder {
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(HEADERS);
    http
}

/// Either an app that wants to pair, or a machine, which has a token instead of a known key.
async fn serve_stranger(io: impl Bytes, pairing: Router, (machines, proved): (Router, Arc<Notify>)) {
    // Its upgraded connection outlives the serving, but not this function, because everything passes through here.
    let (near, far) = duplex(BUFFER);
    let routes = TowerToHyperService::new(machines.fallback_service(pairing));
    let serving = http().serve_connection(TokioIo::new(near), routes).with_upgrades();
    select! {
        (_, ()) = async { join!(serving, carry(io, far)) } => {}
        () = until_proved(&proved) => {}
    }
}

/// Returns after a minute, unless they have shown a known token by then.
pub(crate) async fn until_proved(proved: &Notify) {
    if timeout(TO_PAIR, proved.notified()).await.is_ok() {
        pending::<()>().await;
    }
}

/// Ends when either side does.
async fn carry(io: impl Bytes, far: DuplexStream) {
    let ((mut from_io, mut to_io), (mut from_hub, mut to_hub)) = (split(io), split(far));
    select! {
        _ = copy(&mut from_io, &mut to_hub) => {}
        _ = copy(&mut from_hub, &mut to_io) => {
            to_io.shutdown().await.ok();
        }
    }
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

#[cfg(test)]
mod tests {
    use axum::routing::get;
    use tokio::time::Instant;

    use super::*;

    /// How long someone can stay who sends this and then nothing.
    async fn stays(request: &str) -> Duration {
        let (near, mut far) = duplex(BUFFER);
        let proved = Arc::new(Notify::new());
        let proof = Arc::clone(&proved);
        // Neither answers, so nothing but the limit can end them.
        let unknown = get(async || pending::<()>().await);
        let known = get(async move || {
            proof.notify_one();
            pending::<()>().await;
        });
        let machines = Router::new().route("/unknown", unknown).route("/known", known);
        let before = Instant::now();
        let serving = tokio::spawn(serve_stranger(near, Router::new(), (machines, proved)));
        far.write_all(request.as_bytes()).await.unwrap();
        timeout(Duration::from_mins(5), serving).await.ok();
        before.elapsed()
    }

    #[tokio::test(start_paused = true)]
    async fn only_who_shows_something_can_stay() {
        let ask = |path: &str| format!("GET {path} HTTP/1.1\r\nhost: hub\r\n\r\n");
        assert_eq!(stays("").await, HEADERS);
        assert_eq!(stays(&ask("/unknown")).await, TO_PAIR);
        assert_eq!(stays(&ask("/known")).await, Duration::from_mins(5));
    }
}
