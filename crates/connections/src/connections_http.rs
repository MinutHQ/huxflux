use axum::{Router, extract::DefaultBodyLimit, http::StatusCode, routing::post};
use huxflux_files::Files;
use huxflux_web::Web;

use crate::{
    connections_a2a_http as a2a,
    connections_follow::{Desk, Waiting},
    connections_mcp_http as mcp,
};

/// Enough for the longest text. Files don't come this way.
const MOST_BYTES: usize = 1024 * 1024;

/// What outside agents use, with their own keys. Nothing here accepts a token of an app, a machine or an agent.
pub fn routes(web: &Web, files: &Files) -> Router<Web> {
    let desk = Desk { web: web.clone(), files: files.clone(), waiting: Waiting::default() };
    // Older clients of MCP ask for a stream of news or end their session. It wants exactly this answer.
    let none = async || StatusCode::METHOD_NOT_ALLOWED;
    Router::new()
        .route("/mcp", post(mcp::serve).fallback(none))
        .merge(a2a::routes())
        .layer(DefaultBodyLimit::max(MOST_BYTES))
        .with_state(desk)
}
