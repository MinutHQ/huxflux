use axum::{Extension, Json, extract::State};
use huxflux_kernel::{AgentId, GrantId, RequestId};
use huxflux_web::{Body, Command, Failed, Id, Query, Reply, Snapshot, Web};
use jiff::Timestamp;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        answer_request::answer_request, apply_preset::apply_preset, revoke_grant::revoke_grant,
        set_level::set_level,
    },
    policy_levels::{Action, Level, Preset, Scope},
    policy_model::{Answer, Caller, Grant, Request, Setting},
    policy_queries,
};

pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(get_policy))
        .routes(routes!(change_level))
        .routes(routes!(choose_preset))
        .routes(routes!(list_approvals))
        .routes(routes!(answer))
        .routes(routes!(list_grants))
        .routes(routes!(revoke))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Where {
    /// `default`, or the ID of a project or an agent. Without it, the default.
    scope: Option<Scope>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Whose {
    /// Without it, those of all agents.
    agent: Option<AgentId>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ChangeLevel {
    scope: Scope,
    action: Action,
    /// Without it, what was set in this scope is removed.
    level: Option<Level>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ChoosePreset {
    /// The default or a project.
    scope: Scope,
    preset: Preset,
}

#[derive(Debug, Deserialize, ToSchema)]
struct GiveApproval {
    answer: Answer,
}

/// List how freely agents may do each action.
#[utoipa::path(get, path = "/v1/policy", tag = "policy", params(Where),
    responses((status = 200, body = Snapshot<Vec<Setting>>)))]
async fn get_policy(
    State(web): State<Web>,
    Query(query): Query<Where>,
) -> Result<Json<Snapshot<Vec<Setting>>>, Failed> {
    let scope = query.scope.unwrap_or(Scope::Default);
    web.read(move |connection| policy_queries::settings(connection, scope)).await
}

/// Change how freely agents may do one action.
#[utoipa::path(post, path = "/v1/policy/levels", tag = "policy", request_body = ChangeLevel,
    responses((status = 204)))]
async fn change_level(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ChangeLevel>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_level(tx, caller, new.scope, new.action, new.level)).await
}

/// Set every action at once, for the default or for a project.
#[utoipa::path(post, path = "/v1/policy/preset", tag = "policy", request_body = ChoosePreset,
    responses((status = 204)))]
async fn choose_preset(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ChoosePreset>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| apply_preset(tx, caller, new.scope, new.preset)).await
}

/// List what agents are waiting for your permission to do.
#[utoipa::path(get, path = "/v1/approvals", tag = "policy",
    responses((status = 200, body = Snapshot<Vec<Request>>)))]
async fn list_approvals(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Request>>>, Failed> {
    web.read(policy_queries::waiting_requests).await
}

/// Allow or refuse exactly what an agent asked for, once.
#[utoipa::path(post, path = "/v1/approvals/{id}/answer", tag = "policy", params(("id" = RequestId, Path)),
    request_body = GiveApproval, responses((status = 204)))]
async fn answer(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RequestId>,
    Body(content, command): Body<GiveApproval>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_request(tx, caller, id, content.answer)).await
}

/// List the permissions that you gave in conversation and that still count.
#[utoipa::path(get, path = "/v1/grants", tag = "policy", params(Whose),
    responses((status = 200, body = Snapshot<Vec<Grant>>)))]
async fn list_grants(
    State(web): State<Web>,
    Query(query): Query<Whose>,
) -> Result<Json<Snapshot<Vec<Grant>>>, Failed> {
    web.read(move |connection| policy_queries::active_grants(connection, query.agent, Timestamp::now())).await
}

/// Take back a permission.
#[utoipa::path(delete, path = "/v1/grants/{id}", tag = "policy", params(("id" = GrantId, Path)),
    responses((status = 204)))]
async fn revoke(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<GrantId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| revoke_grant(tx, caller, id)).await
}
