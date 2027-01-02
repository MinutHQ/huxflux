use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ArtifactKeyId, Result};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Snapshot, Web};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    access_artifact_keys_model::{ArtifactKey, KeyContent},
    access_artifact_keys_queries,
    commands::{
        add_artifact_key::add_artifact_key, change_artifact_key::change_artifact_key,
        remove_artifact_key::remove_artifact_key,
    },
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list, add)).routes(routes!(change, remove))
}

#[derive(Serialize, ToSchema)]
struct AddedKey {
    id: ArtifactKeyId,
    /// Shown only this once.
    key: String,
}

/// List the keys of other systems that artifacts are exchanged with.
#[utoipa::path(get, path = "/v1/artifact-keys", tag = "artifact keys",
    responses((status = 200, body = Snapshot<Vec<ArtifactKey>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<ArtifactKey>>>, Failed> {
    web.read(access_artifact_keys_queries::artifact_keys).await
}

/// Make a key for another system. It opens the artifacts that you choose, and nothing else of the hub.
///
/// Give this to other systems, never the token of an app. Without `can`, it may only read.
#[utoipa::path(post, path = "/v1/artifact-keys", tag = "artifact keys", request_body = KeyContent,
    responses((status = 200, body = AddedKey)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, _): Body<KeyContent>,
) -> Result<Json<AddedKey>, Failed> {
    // Without `Web::run`, which would save the key itself.
    let (id, key) = web.store.write(move |tx| add_artifact_key(tx, caller, new)).await?;
    Ok(Json(AddedKey { id, key }))
}

/// Change its name, reach and rights. They count at once.
#[utoipa::path(put, path = "/v1/artifact-keys/{id}", tag = "artifact keys",
    params(("id" = ArtifactKeyId, Path)), request_body = KeyContent, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactKeyId>,
    Body(new, command): Body<KeyContent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_artifact_key(tx, caller, id, new)).await
}

/// Take it back. That also ends requests that are still open.
#[utoipa::path(delete, path = "/v1/artifact-keys/{id}", tag = "artifact keys",
    params(("id" = ArtifactKeyId, Path)), responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactKeyId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_artifact_key(tx, caller, id)).await
}
