use axum::{
    Router,
    extract::{DefaultBodyLimit, Request},
    http::{StatusCode, header::WWW_AUTHENTICATE},
    middleware::{Next, from_fn},
    response::Response,
    routing::post,
};
use huxflux_access::challenge;
use huxflux_files::Files;
use huxflux_web::Web;

use crate::{
    connections_a2a_http as a2a,
    connections_follow::{Desk, Waiting},
    connections_mcp_http as mcp, connections_oauth_http as oauth,
    connections_outbound::Outbound,
};

/// Enough for the longest text. Files don't come this way.
const MOST_BYTES: usize = 1024 * 1024;

/// What outside agents use, with their own keys or after signing in. Nothing here accepts a token of an app, a machine
/// or an agent.
pub fn routes(web: &Web, files: &Files, outbound: Outbound) -> Router<Web> {
    let (web, files) = (web.clone(), files.clone());
    let desk = Desk { web, files, waiting: Waiting::default(), outbound, loading: oauth::loading() };
    // Older clients of MCP ask for a stream of news or end their session. It wants exactly this answer.
    let none = async || StatusCode::METHOD_NOT_ALLOWED;
    Router::new()
        .route("/mcp", post(mcp::serve).fallback(none))
        .merge(a2a::routes())
        .layer(DefaultBodyLimit::max(MOST_BYTES))
        .layer(from_fn(tell_how))
        .merge(oauth::routes())
        .with_state(desk)
}

/// Tells who didn't get in how to sign in.
async fn tell_how(request: Request, next: Next) -> Response {
    let how = challenge(request.headers(), request.uri().path());
    let mut response = next.run(request).await;
    if response.status() == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(WWW_AUTHENTICATE, how);
    }
    response
}
