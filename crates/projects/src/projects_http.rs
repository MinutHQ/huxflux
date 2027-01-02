use axum::{Extension, Json, extract::State};
use huxflux_kernel::{AgentId, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        answer_proposal::answer_proposal, change_project::change_project, create_project::create_project,
        move_project::move_project, pin_project::pin_project, set_leader::set_leader,
    },
    projects_model::{NewProject, Project, ProjectChange, ProjectState},
    projects_proposal::ProposalAnswer,
    projects_queries,
};

pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get, change))
        .routes(routes!(answer))
        .routes(routes!(lead))
        .routes(routes!(move_to))
        .routes(routes!(pin))
        .routes(routes!(unpin))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NextLeader {
    agent: AgentId,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = ProjectMove)]
struct Move {
    /// `active` starts it, goes on after a pause or opens it again. It can't become a draft.
    to: ProjectState,
}

/// List the projects, newest first.
#[utoipa::path(get, path = "/v1/projects", tag = "projects",
    responses((status = 200, body = Snapshot<Vec<Project>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Project>>>, Failed> {
    web.read(projects_queries::projects).await
}

/// Create a project. Its leader gets the goal and starts working.
#[utoipa::path(post, path = "/v1/projects", tag = "projects", request_body = NewProject,
    responses((status = 200, body = Created<ProjectId>)))]
async fn create(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewProject>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: create_project(tx, caller, new)? })).await
}

/// Get a project. Its tasks are in the list of tasks.
#[utoipa::path(get, path = "/v1/projects/{id}", tag = "projects", params(("id" = ProjectId, Path)),
    responses((status = 200, body = Snapshot<Project>)))]
async fn get(State(web): State<Web>, Id(id): Id<ProjectId>) -> Result<Json<Snapshot<Project>>, Failed> {
    web.read(move |connection| projects_queries::project(connection, id)).await
}

/// Change the name, goal, limits or rules.
#[utoipa::path(post, path = "/v1/projects/{id}", tag = "projects", params(("id" = ProjectId, Path)),
    request_body = ProjectChange, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    Body(new, command): Body<ProjectChange>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_project(tx, caller, id, &new)).await
}

/// Approve what the leader proposes, with changes if you want, or say no.
#[utoipa::path(post, path = "/v1/projects/{id}/proposal", tag = "projects",
    params(("id" = ProjectId, Path)), request_body = ProposalAnswer, responses((status = 204)))]
async fn answer(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    Body(new, command): Body<ProposalAnswer>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_proposal(tx, caller, id, new)).await
}

/// Let another agent lead. The earlier leader stays as a worker.
#[utoipa::path(post, path = "/v1/projects/{id}/leader", tag = "projects",
    params(("id" = ProjectId, Path)), request_body = NextLeader, responses((status = 204)))]
async fn lead(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    Body(new, command): Body<NextLeader>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_leader(tx, caller, id, new.agent)).await
}

/// Start, pause, close or reopen a project.
#[utoipa::path(post, path = "/v1/projects/{id}/state", tag = "projects",
    params(("id" = ProjectId, Path)), request_body = Move, responses((status = 204)))]
async fn move_to(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    Body(new, command): Body<Move>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| move_project(tx, caller, id, new.to)).await
}

/// Pin a project, on all devices.
#[utoipa::path(post, path = "/v1/projects/{id}/pin", tag = "projects", params(("id" = ProjectId, Path)),
    responses((status = 204)))]
async fn pin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| pin_project(tx, caller, id, true)).await
}

/// Unpin a project.
#[utoipa::path(post, path = "/v1/projects/{id}/unpin", tag = "projects", params(("id" = ProjectId, Path)),
    responses((status = 204)))]
async fn unpin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ProjectId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| pin_project(tx, caller, id, false)).await
}
