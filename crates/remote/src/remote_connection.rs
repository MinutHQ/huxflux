//! One connection of an app, from its first byte until it ends or its access is taken back.

use std::{future::pending, sync::Arc, time::Duration};

use axum::Router;
use huxflux_access::CLIENT_REMOVED;
use huxflux_kernel::{ClientId, Result};
use huxflux_protocol::Event;
use huxflux_tunnel::{Bytes, PublicKey, accept};
use huxflux_web::Web;
use hyper::{rt::Executor, server::conn::http1};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::conn::auto,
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
use tokio_util::sync::CancellationToken;

use crate::{
    remote_http::pairing_routes, remote_machines::machine_routes, remote_model::Remote,
    remote_queries::client_of,
};

/// How long anyone can stay who has shown neither a known key nor a token.
const TO_PAIR: Duration = Duration::from_mins(1);
const HEADERS: Duration = Duration::from_secs(20);
const BUFFER: usize = 64 * 1024;
/// Requests of one app at the same time, with live updates and the connections of its previews.
const STREAMS: u32 = 200;
/// How much of one upload can be on its way before it is read. Slow ones can't stop the others, because all of them
/// together have as much room as they need.
const WINDOW: u32 = 128 * 1024;
/// An app that opens requests only to give them up again is disconnected after this many that wait.
const RESETS: usize = 20;
const PING: Duration = Duration::from_secs(30);

pub(crate) async fn serve_app(io: impl Bytes + 'static, web: Web, remote: Remote, api: Router) -> Result<()> {
    let (io, key) = accept(io, &remote.identity).await?;
    // Before the look, so that a removal in between is noticed.
    let mut events = web.store.subscribe();
    let known = web.store.read(move |connection| client_of(connection, key)).await?;
    if known.is_none() {
        serve_stranger(io, pairing_routes(web.clone(), remote, key), machine_routes(web, &api)).await;
        return Ok(());
    }
    let ended = CancellationToken::new();
    let _guard = ended.clone().drop_guard();
    // Without upgrades, which would go on after access was taken back.
    let http = http_of_app(ended);
    let serving = http.serve_connection(TokioIo::new(io), TowerToHyperService::new(api));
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

/// What the streams of one connection run on. None of them outlives it.
#[derive(Clone)]
struct Until(CancellationToken);

impl<F: Future<Output: Send> + Send + 'static> Executor<F> for Until {
    fn execute(&self, stream: F) {
        let ended = self.0.clone();
        tokio::spawn(async move { ended.run_until_cancelled(stream).await });
    }
}

/// One request after the other as before, or HTTP/2 with many at once if the app begins with that.
fn http_of_app(ended: CancellationToken) -> auto::Builder<Until> {
    let mut http = auto::Builder::new(Until(ended));
    http.http1().timer(TokioTimer::new()).header_read_timeout(HEADERS);
    http.http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(STREAMS)
        .initial_stream_window_size(WINDOW)
        .initial_connection_window_size(WINDOW * STREAMS)
        .max_send_buf_size(BUFFER)
        .max_pending_accept_reset_streams(RESETS)
        .max_local_error_reset_streams(RESETS * 4)
        .keep_alive_interval(PING)
        .keep_alive_timeout(HEADERS);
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::routing::get;
    use tokio::{
        io::AsyncReadExt,
        sync::{Semaphore, watch},
        time::Instant,
    };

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

    const FROM_APP: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
    const HEADERS_FRAME: u8 = 1;
    const RESET: u8 = 3;
    const GO_AWAY: u8 = 7;

    /// `number` counts from 0. Apps use the odd ones.
    fn frame(kind: u8, flags: u8, number: u32, content: &[u8]) -> Vec<u8> {
        let length = u32::try_from(content.len()).unwrap().to_be_bytes();
        let stream = (number * 2 + 1).to_be_bytes();
        [&length[1..], &[kind, flags], &stream, content].concat()
    }

    /// `GET /` of any host.
    fn ask(number: u32) -> Vec<u8> {
        frame(HEADERS_FRAME, 5, number, &[0x82, 0x86, 0x84, 0x41, 1, b'h'])
    }

    /// Sends all at once. Returns how many requests ran at the same time at most, and the kinds of frames that came
    /// back until the hub ended the connection or said nothing for a while.
    async fn flood(sent: Vec<u8>) -> (usize, Vec<u8>) {
        let running = Arc::new(Semaphore::new(1000));
        let least = Arc::new(AtomicUsize::new(1000));
        let (room, seen) = (Arc::clone(&running), Arc::clone(&least));
        let api = Router::new().fallback(async move || {
            let _place = room.acquire().await;
            seen.fetch_min(room.available_permits(), Ordering::Relaxed);
            pending::<()>().await;
        });
        let (near, far) = duplex(1 << 20);
        let ended = CancellationToken::new();
        let http = http_of_app(ended.clone());
        let serving = tokio::spawn(async move {
            http.serve_connection(TokioIo::new(near), TowerToHyperService::new(api)).await.ok();
        });
        let (mut from_hub, mut to_hub) = split(far);
        to_hub.write_all(&[FROM_APP, &sent].concat()).await.ok();
        let mut kinds = Vec::new();
        let mut head = [0; 9];
        while let Ok(Ok(_)) = timeout(Duration::from_secs(5), from_hub.read_exact(&mut head)).await {
            let [_, high, low, kind, ..] = head;
            kinds.push(kind);
            let mut content = vec![0; usize::from(u16::from_be_bytes([high, low]))];
            from_hub.read_exact(&mut content).await.unwrap();
        }
        ended.cancel();
        serving.abort();
        (1000 - least.load(Ordering::Relaxed), kinds)
    }

    #[tokio::test(start_paused = true)]
    async fn an_app_can_not_run_more_requests_at_once_than_allowed() {
        let (at_once, mut kinds) = flood((0..STREAMS + 50).flat_map(ask).collect()).await;
        assert_eq!(at_once, STREAMS as usize);
        kinds.retain(|kind| *kind == RESET);
        assert_eq!(kinds.len(), 50);
    }

    #[tokio::test(start_paused = true)]
    async fn an_app_that_gives_up_requests_as_fast_as_it_can_is_disconnected() {
        let given_up = |number| [ask(number), frame(RESET, 0, number, &[0, 0, 0, 8])].concat();
        let (at_once, kinds) = flood((0..1000).flat_map(given_up).collect()).await;
        assert!(kinds.contains(&GO_AWAY), "{kinds:?}");
        assert!(at_once <= RESETS + 1, "{at_once}");
        let (_, kinds) = flood((0..5).flat_map(given_up).collect()).await;
        assert!(!kinds.contains(&GO_AWAY), "a few are normal: {kinds:?}");
    }

    #[tokio::test]
    async fn what_a_connection_started_ends_with_it() {
        let ended = CancellationToken::new();
        let (alive, mut watching) = watch::channel(());
        watching.mark_unchanged();
        Until(ended.clone()).execute(async move {
            let _alive = alive;
            pending::<()>().await;
        });
        drop(ended.drop_guard());
        assert!(timeout(HEADERS, watching.changed()).await.unwrap().is_err());
    }
}
