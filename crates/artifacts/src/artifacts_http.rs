use axum::{
    Extension, Json,
    extract::{Path, State},
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
};
use huxflux_kernel::{AgentId, ArtifactId, CommentId, EntryId, Error, ProjectId, Result};
use huxflux_openartifacts::Manifest;
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Sender, Snapshot, Web};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    artifacts_kinds::{Kind, Shown, kind_named, kinds},
    artifacts_model::{Artifact, ArtifactDetails, ArtifactSettings, NewComment, version_not_found},
    artifacts_queries::{self, Filter, find, manifest},
    artifacts_view::{LASTS_MS, View, Views},
    commands::{
        comment_artifact::comment_artifact, remove_artifact::remove_artifact, remove_comment::remove_comment,
        send_comments::send_comments, set_artifact_settings::set_artifact_settings,
    },
};

const MAX_PAGE: u32 = 200;

/// These need `require_client` and an `Extension` with `Views`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(get, remove))
        .routes(routes!(get_version))
        .routes(routes!(view))
        .routes(routes!(comment))
        .routes(routes!(send))
        .routes(routes!(uncomment))
        .routes(routes!(list_kinds))
        .routes(routes!(get_settings, change_settings))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Listing {
    agent: Option<AgentId>,
    project: Option<ProjectId>,
    /// The `number` of the last one you have. Without it, the newest are returned.
    before: Option<u32>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

/// List artifacts, newest first.
#[utoipa::path(get, path = "/v1/artifacts", tag = "artifacts", params(Listing),
    responses((status = 200, body = Snapshot<Vec<Artifact>>)))]
async fn list(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Query(listing): Query<Listing>,
) -> Result<Json<Snapshot<Vec<Artifact>>>, Failed> {
    let Listing { agent, project, before, limit } = listing;
    let filter = Filter { agent, project, before, limit: limit.unwrap_or(50).min(MAX_PAGE) };
    web.read(move |connection| artifacts_queries::artifacts(connection, caller, filter)).await
}

/// Get an artifact with its versions and comments.
#[utoipa::path(get, path = "/v1/artifacts/{id}", tag = "artifacts", params(("id" = ArtifactId, Path)),
    responses((status = 200, body = Snapshot<ArtifactDetails>)))]
async fn get(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
) -> Result<Json<Snapshot<ArtifactDetails>>, Failed> {
    web.read(move |connection| artifacts_queries::artifact(connection, caller, id)).await
}

/// Delete an artifact with all of its versions and comments.
#[utoipa::path(delete, path = "/v1/artifacts/{id}", tag = "artifacts", params(("id" = ArtifactId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_artifact(tx, caller, id)).await
}

/// Get the manifest of a version, which names its files.
///
/// Its `hash` is the SHA-256 of exactly these bytes. Download the files from `/v1/files/{hash}`.
#[utoipa::path(get, path = "/v1/artifacts/{id}/versions/{number}", tag = "artifacts",
    params(("id" = ArtifactId, Path), ("number" = u32, Path)),
    responses((status = 200, body = Manifest)))]
async fn get_version(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Path((id, number)): Path<(String, String)>,
) -> Result<Response, Failed> {
    let id: ArtifactId = id.parse().map_err(|error| Error::invalid("invalid_id", format!("{error}")))?;
    let number = number.parse().map_err(|_| version_not_found())?;
    let read = web.store.read(move |connection| {
        find(connection, caller, id)?;
        manifest(connection, id, number)
    });
    let (_, sealed) = read.await?;
    Ok(([(CONTENT_TYPE, "application/json")], sealed.json).into_response())
}

#[derive(Debug, Deserialize, ToSchema)]
struct Wanted {
    /// The newest one if it is missing.
    version: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
struct Address {
    /// To put behind the hub's address and show in a frame. It works without a token, so don't pass it on.
    path: String,
    version: u32,
    until_ms: i64,
}

/// Get an address that shows a web page in a frame, for an hour.
///
/// A browser without the `Connection-Allowlist` header lets the page use WebRTC. Ask the user there first.
#[utoipa::path(post, path = "/v1/artifacts/{id}/view", tag = "artifacts", params(("id" = ArtifactId, Path)),
    request_body = Wanted, responses((status = 200, body = Address)))]
async fn view(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(client)): Extension<Sender>,
    Extension(views): Extension<Views>,
    Id(id): Id<ArtifactId>,
    Body(wanted, _): Body<Wanted>,
) -> Result<Json<Address>, Failed> {
    let read = web.store.read(move |connection| {
        let artifact = find(connection, caller, id)?;
        let version = wanted.version.unwrap_or(artifact.version);
        let (manifest, _) = manifest(connection, id, version)?;
        if kind_named(&manifest.kind)?.shown != Shown::InFrame {
            let text = "Only web pages need this. Show or download the files of this one.";
            return Err(Error::conflict("not_a_page", text));
        }
        Ok(version)
    });
    let version = read.await?;
    let now_ms = Timestamp::now().as_millisecond();
    let until_ms = now_ms + LASTS_MS;
    let secret = views.open(View { artifact: id, version, client, until_ms }, now_ms)?;
    let path = format!("/view/{}/", secret.reveal());
    Ok(Json(Address { path, version, until_ms }))
}

/// Comment on a version. The agent gets it once you send the comments.
#[utoipa::path(post, path = "/v1/artifacts/{id}/comments", tag = "artifacts",
    params(("id" = ArtifactId, Path)), request_body = NewComment,
    responses((status = 200, body = Created<CommentId>)))]
async fn comment(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    Body(new, command): Body<NewComment>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: comment_artifact(tx, caller, id, new)? })).await
}

/// Send all new comments to the agent that made the artifact, as one message.
#[utoipa::path(post, path = "/v1/artifacts/{id}/comments/send", tag = "artifacts",
    params(("id" = ArtifactId, Path)), responses((status = 200, body = Created<EntryId>)))]
async fn send(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: send_comments(tx, caller, id)? })).await
}

/// Delete a comment that wasn't sent yet.
#[utoipa::path(delete, path = "/v1/artifact-comments/{id}", tag = "artifacts",
    params(("id" = CommentId, Path)), responses((status = 204)))]
async fn uncomment(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<CommentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_comment(tx, caller, id)).await
}

/// List the kinds of artifacts, and how each is shown.
#[utoipa::path(get, path = "/v1/kinds", tag = "artifacts", responses((status = 200, body = Vec<Kind>)))]
async fn list_kinds() -> Json<&'static [Kind]> {
    Json(kinds())
}

/// See whether agents can make artifacts, and how large.
#[utoipa::path(get, path = "/v1/artifact-settings", tag = "artifacts",
    responses((status = 200, body = Snapshot<ArtifactSettings>)))]
async fn get_settings(State(web): State<Web>) -> Result<Json<Snapshot<ArtifactSettings>>, Failed> {
    web.read(artifacts_queries::settings).await
}

/// Choose whether agents can make artifacts, and how large. It applies from each agent's next turn.
#[utoipa::path(post, path = "/v1/artifact-settings", tag = "artifacts", request_body = ArtifactSettings,
    responses((status = 204)))]
async fn change_settings(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ArtifactSettings>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_artifact_settings(tx, caller, &new)).await
}
