use std::time::Duration;

use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{COMMIT_WORK, CommitWork, CommittedWork, PUSH_WORK, PushedWork, WorkspacePlace};
use huxflux_web::{Body, Failed, Id, Web};
use huxflux_workspaces::work_in;
use serde::Deserialize;
use tokio::time::timeout;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::Place;

/// Large repositories and slow networks need a while.
const COMMIT: Duration = Duration::from_mins(1);
const PUSH: Duration = Duration::from_secs(150);
/// Machines report a push on their own. Without it, opening a pull request next would not know the work.
const REPORT: Duration = Duration::from_secs(10);
const LONGEST_MESSAGE: usize = 64 * 1024;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(commit)).routes(routes!(push))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewCommit {
    message: String,
}

/// Commit everything in a workspace that isn't ignored, as the user.
///
/// Hooks don't run, because an agent can have written them. Fails with `nothing_to_commit` if there is nothing new.
#[utoipa::path(post, path = "/v1/workspaces/{id}/commit", tag = "workbench",
    params(("id" = WorkspaceId, Path)), request_body = NewCommit,
    responses((status = 200, body = CommittedWork)))]
async fn commit(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(NewCommit { message }, _): Body<NewCommit>,
) -> Result<Json<CommittedWork>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let content = CommitWork { workspace: id, message: checked(&message)? };
    Ok(Json(place.ask(COMMIT_WORK, &content, COMMIT).await?))
}

/// Push the line of a workspace to where its repository came from, as the user.
///
/// It never replaces commits of others: that fails with `behind`. It is safe to repeat.
#[utoipa::path(post, path = "/v1/workspaces/{id}/push", tag = "workbench",
    params(("id" = WorkspaceId, Path)), request_body = Object, responses((status = 200, body = PushedWork)))]
async fn push(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(_, _): Body<serde_json::Value>,
) -> Result<Json<PushedWork>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let mut events = web.store.subscribe();
    let pushed: PushedWork = place.ask(PUSH_WORK, &WorkspacePlace { workspace: id }, PUSH).await?;
    let known = async {
        while !is_known(&web, id, &pushed).await? {
            events.recv().await.ok();
        }
        Ok::<_, Error>(())
    };
    // The push worked, whether or not the report arrives in time.
    if let Ok(result) = timeout(REPORT, known).await {
        result?;
    }
    Ok(Json(pushed))
}

async fn is_known(web: &Web, id: WorkspaceId, pushed: &PushedWork) -> Result<bool> {
    let PushedWork { address, line, commit } = pushed.clone();
    let read = web.store.read(move |connection| {
        Ok(work_in(connection, id)?.published.iter().any(|one| {
            one.address == address && one.line.as_ref() == Some(&line) && one.commits.contains(&commit)
        }))
    });
    read.await
}

fn checked(message: &str) -> Result<String> {
    let message = message.trim();
    if message.is_empty() || message.len() > LONGEST_MESSAGE || message.contains('\0') {
        return Err(Error::invalid("invalid_message", "Write a commit message of at most 64 KiB."));
    }
    Ok(message.to_owned())
}
