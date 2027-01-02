use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        cancel_update::cancel_update, change_updates::change_updates, install_update::install_update,
    },
    updates_going::Updates,
    updates_model::{ChangeUpdates, InstallUpdate, UpdateState},
    updates_queries,
};

/// These need `require_client` and an `Extension` with `Updates`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(get_state, change))
        .routes(routes!(look))
        .routes(routes!(install, cancel))
}

async fn read(web: &Web, updates: Updates) -> Result<Json<Snapshot<UpdateState>>, Failed> {
    let outcome = updates.0.ways.programs.outcome().await;
    web.read(move |connection| updates_queries::state(connection, &updates, outcome)).await
}

/// Get the version of everything, what is available, and how far an update is.
///
/// Load it again after `updates.changed`. During a change of the hub's version, requests fail for a few seconds.
#[utoipa::path(get, path = "/v1/updates", tag = "updates",
    responses((status = 200, body = Snapshot<UpdateState>)))]
async fn get_state(
    State(web): State<Web>,
    Extension(updates): Extension<Updates>,
) -> Result<Json<Snapshot<UpdateState>>, Failed> {
    read(&web, updates).await
}

/// Choose which versions you get, and what happens by itself. Only the user can.
#[utoipa::path(post, path = "/v1/updates", tag = "updates", request_body = ChangeUpdates,
    responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(updates): Extension<Updates>,
    Body(new, command): Body<ChangeUpdates>,
) -> Result<Reply, Failed> {
    let reply = web.run(command, move |tx| change_updates(tx, caller, new)).await?;
    updates.0.wake.notify_one();
    Ok(reply)
}

/// Look for a new version now, and get the same as from `GET /v1/updates`.
#[utoipa::path(post, path = "/v1/updates/look", tag = "updates",
    responses((status = 200, body = Snapshot<UpdateState>)))]
async fn look(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(updates): Extension<Updates>,
) -> Result<Json<Snapshot<UpdateState>>, Failed> {
    caller.require_user()?;
    updates.look(&web.store).await?;
    updates.0.wake.notify_one();
    read(&web, updates).await
}

/// Install the newest version, and go back if it doesn't start. Only the user can.
///
/// If the hub has it already, machines no longer wait for programs to end, only for agents.
#[utoipa::path(post, path = "/v1/updates/install", tag = "updates", request_body = InstallUpdate,
    responses((status = 204)))]
async fn install(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(updates): Extension<Updates>,
    Body(new, command): Body<InstallUpdate>,
) -> Result<Reply, Failed> {
    let known = updates.clone();
    let reply = web.run(command, move |tx| install_update(tx, caller, &known, new)).await?;
    updates.0.wake.notify_one();
    Ok(reply)
}

/// Take back an update that you asked for, as long as the hub hasn't changed to it.
#[utoipa::path(delete, path = "/v1/updates/install", tag = "updates", responses((status = 204)))]
async fn cancel(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(updates): Extension<Updates>,
    command: Command,
) -> Result<Reply, Failed> {
    let reply = web.run(command, move |tx| cancel_update(tx, caller)).await?;
    updates.0.wake.notify_one();
    Ok(reply)
}
