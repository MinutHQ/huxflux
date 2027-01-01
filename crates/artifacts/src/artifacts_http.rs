use axum::{
    Extension, Json,
    extract::{Path, State},
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
};
use huxflux_commonartifacts::{Manifest, Rights};
use huxflux_kernel::{AgentId, ArtifactId, CommentId, EntryId, Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Sender, Snapshot, Web};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    artifacts_app_http::{__path_app_page, app_page},
    artifacts_export_http::{__path_export, export},
    artifacts_kinds::{Kind, kinds},
    artifacts_model::{Artifact, ArtifactDetails, ArtifactSettings, NewComment, version_not_found},
    artifacts_queries::{self, Filter, manifest_for, page},
    artifacts_view::{LASTS_MS, View, Views},
    commands::{
        allow_agents::allow_agents,
        comment_artifact::comment_artifact,
        copy_artifact::copy_artifact,
        give_artifact::{GivenTo, give_artifact},
        remove_artifact::remove_artifact,
        remove_comment::remove_comment,
        send_comments::send_comments,
        set_artifact_settings::set_artifact_settings,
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
        .routes(routes!(app_page))
        .routes(routes!(export))
        .routes(routes!(comment))
        .routes(routes!(allow))
        .routes(routes!(give))
        .routes(routes!(copy))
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
    let read = web.store.read(move |connection| manifest_for(connection, caller, id, number));
    let (_, sealed) = read.await?;
    Ok(([(CONTENT_TYPE, "application/json")], sealed.json).into_response())
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = WantedVersion)]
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
    let read = web.store.read(move |connection| page(connection, caller, id, wanted.version));
    let (version, _) = read.await?;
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

#[derive(Debug, Deserialize, ToSchema)]
struct Allowed {
    /// Nothing without `read`.
    agents: Rights,
}

/// Choose what the user's agents in other systems may do with an artifact of this hub. At first, nothing.
///
/// If another system pushed it here, this also counts for the agents of this hub that got it.
#[utoipa::path(put, path = "/v1/artifacts/{id}/agents", tag = "artifacts", params(("id" = ArtifactId, Path)),
    request_body = Allowed, responses((status = 204)))]
async fn allow(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    Body(Allowed { agents }, command): Body<Allowed>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| allow_agents(tx, caller, id, &agents)).await
}

/// Make an artifact of its own from the newest version. Comments and what a page saved stay behind.
#[utoipa::path(post, path = "/v1/artifacts/{id}/copies", tag = "artifacts", params(("id" = ArtifactId, Path)),
    responses((status = 200, body = Created<ArtifactId>)))]
async fn copy(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: copy_artifact(tx, caller, id)?.id })).await
}

/// Give an artifact to an agent or a project, or take it back.
///
/// What came from another system stays out of reach for them, unless its home allows agents too.
#[utoipa::path(post, path = "/v1/artifacts/{id}/given", tag = "artifacts", params(("id" = ArtifactId, Path)),
    request_body = GivenTo, responses((status = 204)))]
async fn give(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    Body(given, command): Body<GivenTo>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| give_artifact(tx, caller, id, given)).await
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
#[utoipa::path(get, path = "/v1/kinds", tag = "artifacts", responses((status = 200, body = Snapshot<Vec<Kind>>)))]
async fn list_kinds(State(web): State<Web>) -> Result<Json<Snapshot<&'static [Kind]>>, Failed> {
    web.read(|_| Ok(kinds())).await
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
