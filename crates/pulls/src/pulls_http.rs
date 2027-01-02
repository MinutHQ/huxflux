use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use huxflux_kernel::{AgentId, Error, ProjectId, PullId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        check_code_host::check_code_host, link_pull::link_pull, pass_on_news::pass_on_news,
        refresh_pull::refresh_pull, unlink_pull::unlink_pull,
    },
    pulls_blockers::MergeOptions,
    pulls_code_hosts::CodeHosts,
    pulls_host::PullState,
    pulls_merge::{MergeOutcome, MergePull, merge_options, merge_pull},
    pulls_model::{HostState, Pull, PullDetails},
    pulls_news_http,
    pulls_open::{OpenPull, open_pull},
    pulls_queries,
    pulls_review::{ask_reviewers, set_draft},
};

/// Needs the hub's `CodeHosts` as an extension.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, open))
        .routes(routes!(get))
        .routes(routes!(refresh))
        .routes(routes!(link))
        .routes(routes!(unlink))
        .routes(routes!(pass_on))
        .routes(routes!(draft))
        .routes(routes!(reviewers))
        .routes(routes!(options, merge))
        .routes(routes!(hosts))
        .routes(routes!(check_host))
        .merge(pulls_news_http::routes())
}

#[derive(Clone, Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Filter {
    /// Its name on the code host, such as `owner/name`.
    repository: Option<String>,
    /// `open` includes drafts.
    state: Option<PullState>,
    agent: Option<AgentId>,
    /// Those of every agent in it.
    project: Option<ProjectId>,
}

impl Filter {
    fn has(&self, pull: &Pull) -> bool {
        let state = pull.summary.as_ref().map(|summary| summary.state);
        let has_state = |wanted| match wanted {
            PullState::Open => state.is_some_and(PullState::is_open),
            _ => state == Some(wanted),
        };
        self.repository.as_ref().is_none_or(|name| name.eq_ignore_ascii_case(&pull.repository))
            && self.state.is_none_or(has_state)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewLink {
    agent: AgentId,
    /// The address of its page.
    url: String,
}

#[derive(Debug, Deserialize, ToSchema)]
struct Unlink {
    agent: AgentId,
}

#[derive(Debug, Deserialize, ToSchema)]
struct PassOn {
    agent: AgentId,
    /// From the `held` of the pull request.
    item: String,
}

/// List the pull requests that agents work on, open ones first and then the newest.
#[utoipa::path(get, path = "/v1/pulls", tag = "pulls", params(Filter),
    responses((status = 200, body = Snapshot<Vec<Pull>>)))]
async fn list(
    State(web): State<Web>,
    Query(filter): Query<Filter>,
) -> Result<Json<Snapshot<Vec<Pull>>>, Failed> {
    web.read(move |connection| {
        let mut pulls = match filter.project {
            Some(project) => pulls_queries::pulls_in_project(connection, project)?,
            None => pulls_queries::pulls(connection)?,
        };
        if let Some(agent) = filter.agent {
            pulls.retain(|pull| pull.links.iter().any(|link| link.agent == agent));
        }
        pulls.retain(|pull| filter.has(pull));
        Ok(pulls)
    })
    .await
}

#[derive(Debug, Deserialize, ToSchema)]
struct PullDraft {
    /// False makes it ready for review.
    draft: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
struct AskReviewers {
    /// By their names on the code host. Without them, everyone whose last review wasn't an approval.
    reviewers: Option<Vec<String>>,
}

#[derive(Debug, Serialize, ToSchema)]
struct AskedReviewers {
    reviewers: Vec<String>,
}

/// Open a pull request for the work of a workspace, as the user. Push the work first.
///
/// If there is an open one for the same lines, it returns that one, so it is safe to repeat.
#[utoipa::path(post, path = "/v1/pulls", tag = "pulls", request_body = OpenPull,
    responses((status = 200, body = Created<PullId>)))]
async fn open(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Body(new, _): Body<OpenPull>,
) -> Result<Json<Created<PullId>>, Failed> {
    Ok(Json(Created { id: open_pull(&web.store, &hosts, caller, new).await? }))
}

/// Get a pull request with its checks, reviews and comments, as they were last read.
#[utoipa::path(get, path = "/v1/pulls/{id}", tag = "pulls",
    params(("id" = PullId, Path)), responses((status = 200, body = Snapshot<PullDetails>)))]
async fn get(State(web): State<Web>, Id(id): Id<PullId>) -> Result<Json<Snapshot<PullDetails>>, Failed> {
    web.read(move |connection| pulls_queries::pull(connection, id)).await
}

/// Ask the code host about a pull request now, such as when the user opens it. An event says what changed.
#[utoipa::path(post, path = "/v1/pulls/{id}/refresh", tag = "pulls",
    params(("id" = PullId, Path)), request_body = Object, responses((status = 204)))]
async fn refresh(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PullId>,
    Body(_, command): Body<serde_json::Value>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| refresh_pull(tx, caller, id)).await
}

/// Say that an agent works on a pull request that wasn't found by itself.
#[utoipa::path(post, path = "/v1/pulls/link", tag = "pulls", request_body = NewLink,
    responses((status = 200, body = Created<PullId>)))]
async fn link(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Body(new, command): Body<NewLink>,
) -> Result<Reply, Failed> {
    let address = hosts.find(&new.url)?;
    web.run(command, move |tx| Ok(Created { id: link_pull(tx, caller, new.agent, address)? })).await
}

/// Say that an agent doesn't work on a pull request. It isn't found again for that agent.
#[utoipa::path(post, path = "/v1/pulls/{id}/unlink", tag = "pulls",
    params(("id" = PullId, Path)), request_body = Unlink, responses((status = 204)))]
async fn unlink(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PullId>,
    Body(content, command): Body<Unlink>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| unlink_pull(tx, caller, id, content.agent)).await
}

/// Send an agent a review or comment that was held back.
#[utoipa::path(post, path = "/v1/pulls/{id}/pass-on", tag = "pulls",
    params(("id" = PullId, Path)), request_body = PassOn, responses((status = 204)))]
async fn pass_on(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Id(id): Id<PullId>,
    Body(content, command): Body<PassOn>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| pass_on_news(tx, caller, &hosts, id, content.agent, &content.item)).await
}

/// Make a pull request ready for review, or a draft again. Only the user can, and it is safe to repeat.
#[utoipa::path(post, path = "/v1/pulls/{id}/draft", tag = "pulls",
    params(("id" = PullId, Path)), request_body = PullDraft, responses((status = 204)))]
async fn draft(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Id(id): Id<PullId>,
    Body(content, _): Body<PullDraft>,
) -> Result<StatusCode, Failed> {
    set_draft(&web.store, &hosts, caller, id, content.draft).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ask people to review a pull request again, as the user.
#[utoipa::path(post, path = "/v1/pulls/{id}/reviewers", tag = "pulls",
    params(("id" = PullId, Path)), request_body = AskReviewers,
    responses((status = 200, body = AskedReviewers)))]
async fn reviewers(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Id(id): Id<PullId>,
    Body(content, _): Body<AskReviewers>,
) -> Result<Json<AskedReviewers>, Failed> {
    let reviewers = ask_reviewers(&web.store, &hosts, caller, id, content.reviewers).await?;
    Ok(Json(AskedReviewers { reviewers }))
}

/// Ask the code host how a pull request can be merged now, and what stands in the way.
#[utoipa::path(get, path = "/v1/pulls/{id}/merge", tag = "pulls",
    params(("id" = PullId, Path)), responses((status = 200, body = MergeOptions)))]
async fn options(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Id(id): Id<PullId>,
) -> Result<Json<MergeOptions>, Failed> {
    Ok(Json(merge_options(&web.store, &hosts, caller, id).await?))
}

/// Merge exactly the commit that the user saw. It is safe to repeat.
///
/// Requirements are only skipped if `skip_requirements` names all of them, or it is refused.
#[utoipa::path(post, path = "/v1/pulls/{id}/merge", tag = "pulls",
    params(("id" = PullId, Path)), request_body = MergePull, responses((status = 200, body = MergeOutcome)))]
async fn merge(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Id(id): Id<PullId>,
    Body(content, _): Body<MergePull>,
) -> Result<Json<MergeOutcome>, Failed> {
    let store = web.store.clone();
    // Of its own, so that it ends properly when the app goes away meanwhile.
    let merging = web.tasks.spawn(async move { merge_pull(&store, &hosts, caller, id, content).await }).await;
    Ok(Json(merging.map_err(Error::internal)??))
}

/// List the code hosts, with their own words for things and whether they can be reached.
#[utoipa::path(get, path = "/v1/code-hosts", tag = "pulls",
    responses((status = 200, body = Snapshot<Vec<HostState>>)))]
async fn hosts(
    State(web): State<Web>,
    Extension(hosts): Extension<CodeHosts>,
) -> Result<Json<Snapshot<Vec<HostState>>>, Failed> {
    web.read(move |connection| pulls_queries::host_states(connection, &hosts)).await
}

/// Ask a code host again now, such as after the user signed in there. `code_host.changed` comes at once with
/// `is_checking`, and again with the result. Without a known repository, nothing is asked. Fails with `host_asked_to_wait` while the host refuses more requests.
#[utoipa::path(post, path = "/v1/code-hosts/{id}/check", tag = "pulls",
    params(("id" = String, Path, description = "Such as `code.example.com`")), responses((status = 204)))]
async fn check_host(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(hosts): Extension<CodeHosts>,
    Path(id): Path<String>,
    command: Command,
) -> Result<Reply, Failed> {
    if !hosts.describe().iter().any(|host| host.id == id) {
        return Err(Error::not_found("code_host_not_found", "There is no such code host.").into());
    }
    web.run(command, move |tx| check_code_host(tx, caller, &id)).await
}
