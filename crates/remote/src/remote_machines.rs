//! What a machine far away can use: only what a runner needs. Each of these checks the runner's own token.

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::any_service,
};
use huxflux_access::{authenticate_client, bearer};
use huxflux_kernel::{Error, ErrorKind};
use huxflux_web::{Failed, Web};
use tokio::sync::Notify;

const PATHS: [&str; 8] = [
    "/v1/machines/pair",
    "/v1/runner",
    "/v1/mcp",
    "/v1/turns/{id}/handover",
    "/v1/credentials/{id}/header",
    "/v1/uploads",
    "/v1/uploads/{hash}",
    "/v1/files/{hash}",
];

/// Tells once one of them has accepted a token or a code.
pub(crate) fn machine_routes(web: Web, api: &Router) -> (Router, Arc<Notify>) {
    let proved = Arc::new(Notify::new());
    let mut routes = Router::new();
    for path in PATHS {
        routes = routes.route(path, any_service(api.clone()));
    }
    (routes.route_layer(from_fn_with_state((web, Arc::clone(&proved)), let_machines)), proved)
}

async fn let_machines(
    State((web, proved)): State<(Web, Arc<Notify>)>,
    request: Request,
    next: Next,
) -> Result<Response, Failed> {
    if let Ok(token) = bearer(request.headers()) {
        let token = token.to_owned();
        let found = web.store.read(move |connection| authenticate_client(connection, &token)).await;
        // An app's token alone, which could be stolen, opens nothing from elsewhere.
        if !matches!(&found, Err(error) if error.kind() == ErrorKind::Unauthenticated) {
            return Err(Failed(Error::denied("not_paired", "Pair this app with the hub first.")));
        }
    }
    let response = next.run(request).await;
    if response.status().is_success() || response.status() == StatusCode::SWITCHING_PROTOCOLS {
        proved.notify_one();
    }
    Ok(response)
}
