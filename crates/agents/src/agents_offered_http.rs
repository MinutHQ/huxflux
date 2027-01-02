use axum::{Extension, Json, extract::State};
use huxflux_kernel::MachineId;
use huxflux_policy::Caller;
use huxflux_web::{Failed, Query, Snapshot, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::agents_offered::{HarnessSettings, harness_settings};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(before_it_starts))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct ForHarness {
    harness: String,
    machine: MachineId,
}

/// The models, effort, modes and switches that a new agent would probably have.
///
/// This is what the last agent with this harness listed, so it can be old. Nothing is started to find out.
#[utoipa::path(get, path = "/v1/harness-settings", tag = "agents", params(ForHarness),
    responses((status = 200, body = Snapshot<HarnessSettings>)))]
async fn before_it_starts(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Query(ForHarness { harness, machine }): Query<ForHarness>,
) -> Result<Json<Snapshot<HarnessSettings>>, Failed> {
    caller.require_user()?;
    web.read(move |connection| harness_settings(connection, machine, &harness)).await
}
