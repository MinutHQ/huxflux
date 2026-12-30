use axum::{Extension, Json, extract::State};
use huxflux_kernel::{TaskId, TrackerId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_issue::add_issue, change_tracker::change_tracker, connect_tracker::connect_tracker,
        disconnect_tracker::disconnect_tracker, refresh_tracker::refresh_tracker, unlink_issue::unlink_issue,
    },
    trackers_model::{NewConnection, NewIssue, Overview, TrackerChange},
    trackers_queries,
    trackers_tracker::Trackers,
};

/// These need an `Extension` with the hub's `Trackers`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(overview, connect))
        .routes(routes!(change, disconnect))
        .routes(routes!(refresh))
        .routes(routes!(add))
        .routes(routes!(unlink))
}

/// Get the issue trackers that can be connected, and those that are.
#[utoipa::path(get, path = "/v1/trackers", tag = "trackers",
    responses((status = 200, body = Snapshot<Overview>)))]
async fn overview(
    State(web): State<Web>,
    Extension(trackers): Extension<Trackers>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    web.read(move |connection| trackers_queries::overview(connection, &trackers)).await
}

/// Connect an issue tracker. Issues that match a filter become tasks, and both stay in step.
#[utoipa::path(post, path = "/v1/trackers", tag = "trackers", request_body = NewConnection,
    responses((status = 200, body = Created<TrackerId>)))]
async fn connect(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(trackers): Extension<Trackers>,
    Body(new, command): Body<NewConnection>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: connect_tracker(tx, caller, &trackers, new)? })).await
}

/// Change the key, the filters or what is sent.
#[utoipa::path(post, path = "/v1/trackers/{id}", tag = "trackers", params(("id" = TrackerId, Path)),
    request_body = TrackerChange, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TrackerId>,
    Body(new, command): Body<TrackerChange>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_tracker(tx, caller, id, new)).await
}

/// Forget an issue tracker and its key. Tasks and issues stay as they are.
#[utoipa::path(delete, path = "/v1/trackers/{id}", tag = "trackers", params(("id" = TrackerId, Path)),
    responses((status = 204)))]
async fn disconnect(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TrackerId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| disconnect_tracker(tx, caller, id)).await
}

/// Ask an issue tracker for news now, and try again what failed.
#[utoipa::path(post, path = "/v1/trackers/{id}/refresh", tag = "trackers", params(("id" = TrackerId, Path)),
    responses((status = 204)))]
async fn refresh(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TrackerId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| refresh_tracker(tx, caller, id)).await
}

/// Make a task from an issue, or link it to one. Returns the task. Its `issue` says how reading it went.
#[utoipa::path(post, path = "/v1/issues", tag = "trackers", request_body = NewIssue,
    responses((status = 200, body = Created<TaskId>)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(trackers): Extension<Trackers>,
    Body(new, command): Body<NewIssue>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: add_issue(tx, caller, &trackers, &new)? })).await
}

/// Separate a task from its issue. Both stay as they are.
#[utoipa::path(delete, path = "/v1/tasks/{id}/issue", tag = "trackers", params(("id" = TaskId, Path)),
    responses((status = 204)))]
async fn unlink(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| unlink_issue(tx, caller, id)).await
}
