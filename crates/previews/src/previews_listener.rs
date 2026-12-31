//! What a browser reaches at the address of a preview.

use std::{convert::Infallible, future::pending, sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{HeaderValue, Method, Request, Response, StatusCode, header},
};
use huxflux_store::Clock;
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{
    net::{TcpListener, TcpStream},
    select,
    sync::{Semaphore, watch},
    time::sleep,
};
use tokio_util::sync::CancellationToken;

use crate::{
    previews_door::{OPEN, is_for, is_from_itself, key},
    previews_headers::protect,
    previews_state::Open,
};

/// Browsers open up to six for pages, and one for each `WebSocket`.
const CONNECTIONS: usize = 128;
const HEADERS: Duration = Duration::from_secs(20);
/// When the system has no more room for connections.
const PAUSE: Duration = Duration::from_millis(100);

pub(crate) async fn serve(listener: TcpListener, open: Arc<Open>, clock: Clock) {
    let room = Arc::new(Semaphore::new(CONNECTIONS));
    let accepting = async {
        loop {
            let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
            let Ok((stream, _)) = listener.accept().await else {
                sleep(PAUSE).await;
                continue;
            };
            let (open, clock) = (Arc::clone(&open), clock.clone());
            tokio::spawn(async move {
                let end = open.end.clone();
                end.run_until_cancelled(connection(stream, open, clock)).await;
                drop(place);
            });
        }
    };
    open.end.run_until_cancelled(accepting).await;
}

async fn connection(stream: TcpStream, open: Arc<Open>, clock: Clock) {
    stream.set_nodelay(true).ok();
    let (user, used_by) = watch::channel(None);
    let user = Arc::new(user);
    let answer = service_fn(move |request: Request<Incoming>| {
        let (open, clock, user) = (Arc::clone(&open), clock.clone(), Arc::clone(&user));
        async move { Ok::<_, Infallible>(answer(&open, request, &clock, &user).await) }
    });
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(HEADERS);
    select! {
        // Fails when the browser goes away.
        _ = http.serve_connection(TokioIo::new(stream), answer).with_upgrades() => {}
        () = thrown_out(used_by) => {}
    }
}

/// Waits until whoever sent the last request on a connection may not use the preview any more.
async fn thrown_out(mut used_by: watch::Receiver<Option<CancellationToken>>) {
    loop {
        let user = used_by.borrow_and_update().clone();
        let has_to_go = async {
            match user {
                Some(user) => user.cancelled().await,
                None => pending().await,
            }
        };
        select! {
            () = has_to_go => return,
            changed = used_by.changed() => if changed.is_err() { return pending().await },
        }
    }
}

async fn answer(
    open: &Open,
    request: Request<Incoming>,
    clock: &Clock,
    user: &watch::Sender<Option<CancellationToken>>,
) -> Response<Body> {
    let (parts, body) = request.into_parts();
    if !is_for(&open.address, &parts) {
        return page(open, StatusCode::MISDIRECTED_REQUEST, "This isn't the address of the preview.", None);
    }
    if parts.uri.path() == OPEN {
        let given = parts.uri.query().and_then(|query| query.strip_prefix("key="));
        let now_ms = clock.now().as_millisecond();
        let let_in = given.filter(|_| parts.method == Method::GET).map(|key| open.let_in(key, now_ms));
        return match let_in {
            Some(Ok(Some(key))) => welcome(open, &key),
            Some(Err(error)) => {
                tracing::warn!(%error, "can't open a preview");
                page(open, StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Try again.", None)
            }
            _ => {
                let text =
                    "This link was used already, or it is too old. Open the preview from Huxflux again.";
                page(open, StatusCode::FORBIDDEN, text, None)
            }
        };
    }
    let Some(until) = key(&parts.headers, &open.cookie).and_then(|key| open.knows(key)) else {
        return page(open, StatusCode::FORBIDDEN, "Open this preview from Huxflux.", None);
    };
    user.send_replace(Some(until.clone()));
    if !is_from_itself(&open.address, &parts) {
        return page(open, StatusCode::FORBIDDEN, "Another website can't use this preview.", None);
    }
    match open.proxy.forward(Request::from_parts(parts, Body::new(body)), until).await {
        Ok(response) => response,
        Err(why) => {
            tracing::debug!("a preview got no answer: {why}");
            let text = format!(
                "Nothing answers on port {} now. This page tries again by itself.",
                open.preview.port
            );
            page(open, StatusCode::BAD_GATEWAY, &text, Some("2"))
        }
    }
}

/// The cookie counts only for requests from the preview itself, so the page has to go on by itself. A redirect would
/// still belong to the app that the link was opened from.
fn welcome(open: &Open, key: &str) -> Response<Body> {
    let mut response = page(open, StatusCode::OK, "Opening the preview.", Some("0;url=/"));
    let cookie = format!("{}={key}; Path=/; HttpOnly; SameSite=Strict", open.cookie);
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

/// `text` is always ours, so it needs no escaping.
fn page(open: &Open, status: StatusCode, text: &str, refresh: Option<&str>) -> Response<Body> {
    let refresh = refresh.map(|content| format!(r#"<meta http-equiv="refresh" content="{content}">"#));
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">{}<title>Preview</title><body style="font:16px system-ui;margin:3rem"><p>{text}</p></body></html>"#,
        refresh.unwrap_or_default()
    );
    let mut response = Response::new(Body::from(html));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    protect(headers, &open.address);
    response
}
