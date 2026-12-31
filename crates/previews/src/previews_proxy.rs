//! Passes requests on to the server, and its answers back.

use std::time::Duration;

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, Method, Request, Response, StatusCode, Uri, header},
};
use futures_util::{StreamExt, stream};
use hyper::upgrade::OnUpgrade;
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioIo, TokioTimer},
};
use tokio::io::copy_bidirectional;
use tokio_util::sync::CancellationToken;

use crate::{
    previews_headers::{Sides, has_links, is_websocket, to_browser, to_server},
    previews_links::Links,
    previews_network::Address,
    previews_upstream::Upstream,
};

/// Enough for the many files of one page. Longer, a request could meet a connection that the server is closing.
const IDLE: Duration = Duration::from_secs(1);
const MOST_IDLE: usize = 6;

pub(crate) struct Proxy {
    upstream: Upstream,
    client: Client<Upstream, Body>,
    address: Address,
    port: u16,
}

impl Proxy {
    pub(crate) fn new(upstream: Upstream, address: Address, port: u16) -> Self {
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(IDLE)
            .pool_max_idle_per_host(MOST_IDLE)
            .set_host(false)
            .build(upstream.clone());
        Self { upstream, client, address, port }
    }

    /// `until` ends a connection that became a `WebSocket`, which lives longer than its request.
    pub(crate) async fn forward(
        &self,
        mut request: Request<Body>,
        until: (CancellationToken, CancellationToken),
    ) -> anyhow::Result<Response<Body>> {
        self.upstream.learn().await?;
        let sides = Sides { own: self.address.clone(), port: self.port, has_tls: self.upstream.has_tls() };
        to_server(request.headers_mut(), &sides);
        let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
        // Only for the client here. The connection is the same for every address.
        *request.uri_mut() = format!("http://{}{path}", sides.server()).parse::<Uri>()?;
        *request.version_mut() = axum::http::Version::HTTP_11;
        let browser = is_websocket(request.headers()).then(|| hyper::upgrade::on(&mut request));
        let method = request.method().clone();
        let answered = self.client.request(request).await.inspect_err(|_| self.upstream.failed())?;
        let mut response = answered.map(Body::new);
        to_browser(response.headers_mut(), &sides);
        if response.status() == StatusCode::SWITCHING_PROTOCOLS {
            let browser = browser.filter(|_| is_websocket(response.headers()));
            let browser =
                browser.ok_or_else(|| anyhow::anyhow!("the server switched without being asked"))?;
            tokio::spawn(tunnel(browser, hyper::upgrade::on(&mut response), until));
            return Ok(response);
        }
        // A part of a text would have another length than the browser asked for.
        let is_whole = response.status() != StatusCode::PARTIAL_CONTENT && method != Method::HEAD;
        if is_whole && has_links(response.headers()) {
            return Ok(with_links(response, Links::new(self.port, &self.address)));
        }
        Ok(response)
    }
}

async fn tunnel(browser: OnUpgrade, server: OnUpgrade, until: (CancellationToken, CancellationToken)) {
    let carrying = async {
        let (browser, server) = tokio::try_join!(browser, server).ok()?;
        copy_bidirectional(&mut TokioIo::new(browser), &mut TokioIo::new(server)).await.ok()
    };
    tokio::select! {
        _ = carrying => {}
        () = until.0.cancelled() => {}
        () = until.1.cancelled() => {}
    }
}

/// Each piece goes on at once, for servers that send their answer bit by bit.
fn with_links(response: Response<Body>, links: Links) -> Response<Body> {
    let (mut parts, body) = response.into_parts();
    forget_length(&mut parts.headers);
    let changed = stream::unfold(Some((body.into_data_stream(), links)), |state| async {
        let (mut body, mut links) = state?;
        loop {
            match body.next().await {
                Some(Ok(piece)) => {
                    let piece = links.push(&piece);
                    if !piece.is_empty() {
                        return Some((Ok(Bytes::from(piece)), Some((body, links))));
                    }
                }
                Some(Err(error)) => return Some((Err(error), None)),
                None => {
                    let rest = links.finish();
                    return (!rest.is_empty()).then(|| (Ok(Bytes::from(rest)), None));
                }
            }
        }
    });
    Response::from_parts(parts, Body::from_stream(changed))
}

/// The text can become longer.
fn forget_length(headers: &mut HeaderMap) {
    for name in [header::CONTENT_LENGTH, header::ACCEPT_RANGES] {
        headers.remove(name);
    }
}
