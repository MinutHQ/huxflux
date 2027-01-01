use std::{pin::pin, time::Duration};

use axum::{Extension, Json, extract::State, http::StatusCode};
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{
    COMMIT_WORK, CommitWork, CommittedWork, PUSH_WORK, PushedWork, STOP_CHECKS, WorkspacePlace,
};
use huxflux_web::{Body, Failed, Id, Web};
use huxflux_workspaces::work_in;
use serde::Deserialize;
use tokio::time::timeout;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::{PATIENCE, Place};

/// Large repositories and slow networks need a while.
const COMMIT: Duration = Duration::from_mins(1);
/// As long as the slowest checks that people wait for before a commit.
const CHECK_SECONDS: u32 = 300;
/// A sandbox with checks in it isn't paused.
const STILL_IN_USE: Duration = Duration::from_secs(20);
const PUSH: Duration = Duration::from_secs(150);
/// Machines report a push on their own. Without it, opening a pull request next would not know the work.
const REPORT: Duration = Duration::from_secs(10);
const LONGEST_MESSAGE: usize = 64 * 1024;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(commit, stop_checks)).routes(routes!(push))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewCommit {
    message: String,
    /// Commits without the checks of the repository, such as after they failed.
    #[serde(default)]
    without_checks: bool,
}

/// Commit everything in a workspace that isn't ignored, as the user.
///
/// The repository's checks run first, for up to 5 minutes, and can access the same as the agent there.
#[utoipa::path(post, path = "/v1/workspaces/{id}/commit", tag = "workbench",
    params(("id" = WorkspaceId, Path)), request_body = NewCommit,
    responses((status = 200, body = CommittedWork)))]
async fn commit(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(NewCommit { message, without_checks }, _): Body<NewCommit>,
) -> Result<Json<CommittedWork>, Failed> {
    let message = checked(&message)?;
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let limits = place.limits.clone();
    let content = CommitWork { workspace: id, message, limits, without_checks, seconds: CHECK_SECONDS };
    let patience = Duration::from_secs(CHECK_SECONDS.into()) + COMMIT;
    let mut done = pin!(place.ask(COMMIT_WORK, &content, patience));
    loop {
        if let Ok(done) = timeout(STILL_IN_USE, &mut done).await {
            return Ok(Json(done?));
        }
        place.note_use(&web);
    }
}

/// Stop the checks before a commit, and everything that they started.
///
/// The commit then fails with `checks_stopped`. It is safe to repeat, also if none run.
#[utoipa::path(delete, path = "/v1/workspaces/{id}/commit", tag = "workbench",
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn stop_checks(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
) -> Result<StatusCode, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.ask::<()>(STOP_CHECKS, &WorkspacePlace { workspace: id }, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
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
