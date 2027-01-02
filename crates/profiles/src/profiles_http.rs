use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ProfileId, ProjectId};
use huxflux_policy::{Caller, Scope};
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        create_profile::create_profile, remove_profile::remove_profile, set_access::set_access,
        update_profile::update_profile,
    },
    profiles_credentials_http,
    profiles_model::{Access, AccessInfo, Profile, ProfileContent},
    profiles_queries,
};

pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(change, remove))
        .routes(routes!(get_access, choose_access))
        .merge(profiles_credentials_http::routes())
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Where {
    /// Without it, the default.
    project: Option<ProjectId>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ChooseAccess {
    scope: Scope,
    /// Without it, what was chosen in this scope is removed.
    access: Option<Access>,
}

/// List the profiles: what an agent with limits can reach.
#[utoipa::path(get, path = "/v1/profiles", tag = "access",
    responses((status = 200, body = Snapshot<Vec<Profile>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Profile>>>, Failed> {
    web.read(profiles_queries::profiles).await
}

/// Add a profile.
#[utoipa::path(post, path = "/v1/profiles", tag = "access", request_body = ProfileContent,
    responses((status = 200, body = Created<ProfileId>)))]
async fn create(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ProfileContent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: create_profile(tx, caller, new)? })).await
}

/// Change a profile, for everyone who has it.
#[utoipa::path(put, path = "/v1/profiles/{id}", tag = "access", params(("id" = ProfileId, Path)),
    request_body = ProfileContent, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProfileId>,
    Body(new, command): Body<ProfileContent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| update_profile(tx, caller, id, new)).await
}

/// Delete a profile that nobody has.
#[utoipa::path(delete, path = "/v1/profiles/{id}", tag = "access", params(("id" = ProfileId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProfileId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_profile(tx, caller, id)).await
}

/// Get where agents run and what they can access, by default or in a project. Each agent has its own address for this.
#[utoipa::path(get, path = "/v1/access", tag = "access", params(Where),
    responses((status = 200, body = Snapshot<AccessInfo>)))]
async fn get_access(
    State(web): State<Web>,
    Query(query): Query<Where>,
) -> Result<Json<Snapshot<AccessInfo>>, Failed> {
    let scope = query.project.map_or(Scope::Default, Scope::Project);
    web.read(move |connection| profiles_queries::access_in(connection, scope, None)).await
}

/// Choose where agents run and what they can access: by default, in a project, or one agent. Applies from their next turn on.
#[utoipa::path(post, path = "/v1/access", tag = "access", request_body = ChooseAccess,
    responses((status = 204)))]
async fn choose_access(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ChooseAccess>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_access(tx, caller, new.scope, new.access)).await
}
