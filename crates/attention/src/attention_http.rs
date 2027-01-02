use axum::{Json, extract::State};
use huxflux_web::{Failed, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{attention_model::Need, attention_queries::needs};

/// These need `require_client`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list))
}

/// List everything that waits for the user, the most urgent first.
///
/// Load it again after a `needs_you.changed` event, and answer at `answer_at`.
#[utoipa::path(get, path = "/v1/needs-you", tag = "needs you",
    responses((status = 200, body = Snapshot<Vec<Need>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Need>>>, Failed> {
    web.read(needs).await
}
