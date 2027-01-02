use std::path::PathBuf;

use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_pulls::CodeHosts;
use huxflux_web::{Body, Failed, Query, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::start_import::start_import,
    importer_chats_http,
    importer_model::{Import, NewImport, Preview},
    importer_preview,
    importer_running::Ports,
    importer_store,
};

/// Where the earlier database is copied to, and where the earlier version could answer.
#[derive(Clone, Debug)]
pub struct Copies {
    /// Only for this. What is in it is removed when the hub starts.
    pub folder: PathBuf,
    pub ports: Ports,
}

/// These need `require_client`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(get, start))
        .routes(routes!(preview))
        .merge(importer_chats_http::routes())
}

/// Get the last import from the earlier version of Huxflux, if there was one.
#[utoipa::path(get, path = "/v1/import", tag = "import",
    responses((status = 200, body = Snapshot<Option<Import>>)))]
async fn get(State(web): State<Web>) -> Result<Json<Snapshot<Option<Import>>>, Failed> {
    web.read(importer_store::import).await
}

/// Import what is new since the last time.
///
/// It goes on in the background, also after a restart. `import.changed` tells how far it is.
#[utoipa::path(post, path = "/v1/import", tag = "import", request_body = NewImport,
    responses((status = 204)))]
async fn start(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewImport>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| start_import(tx, caller, &new)).await
}

/// See what an import would do now, without changing anything.
///
/// It takes a while if there is much data.
#[utoipa::path(get, path = "/v1/import/preview", tag = "import", params(NewImport),
    responses((status = 200, body = Preview)))]
async fn preview(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Extension(copies): Extension<Copies>,
    Query(new): Query<NewImport>,
) -> Result<Json<Preview>, Failed> {
    caller.require_user()?;
    Ok(Json(importer_preview::preview(&web.store, &hosts, &copies, &new).await?))
}
