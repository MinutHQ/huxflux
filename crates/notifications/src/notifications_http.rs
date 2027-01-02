use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ClientId, DeviceId, Error, Result};
use huxflux_policy::{Caller, Scope};
use huxflux_web::{Body, Command, Failed, Id, Reply, Sender, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_device::add_device, choose::choose, remove_device::remove_device,
        set_quiet_hours::set_quiet_hours, test_device::test_device,
    },
    notifications_model::{NewDevice, Overview},
    notifications_notice::Topic,
    notifications_queries,
    notifications_quiet::QuietHours,
    notifications_way::Ways,
};

/// These need `require_client` and an `Extension` with the hub's `Ways`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(overview))
        .routes(routes!(add))
        .routes(routes!(remove))
        .routes(routes!(test))
        .routes(routes!(choice))
        .routes(routes!(quiet_hours))
}

#[derive(Debug, Serialize, ToSchema)]
struct AddedDevice {
    id: DeviceId,
    /// Proves to a webhook that a message is from this hub. Shown only this once.
    secret: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct Choose {
    scope: Scope,
    /// Without one, all kinds that have no choice of their own.
    kind: Option<Topic>,
    /// Without one, the choice is removed.
    wanted: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct SetQuietHours {
    /// Without them, notifications arrive at any time.
    hours: Option<QuietHours>,
}

/// Get the devices that are notified, and about what.
#[utoipa::path(get, path = "/v1/notifications", tag = "notifications",
    responses((status = 200, body = Snapshot<Overview>)))]
async fn overview(
    State(web): State<Web>,
    Extension(ways): Extension<Ways>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    web.read(move |connection| notifications_queries::overview(connection, &ways)).await
}

/// Notify a device. An app does this for itself, and again when its address changes.
#[utoipa::path(post, path = "/v1/notifications/devices", tag = "notifications", request_body = NewDevice,
    responses((status = 200, body = AddedDevice)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(ways): Extension<Ways>,
    Extension(Sender(sender)): Extension<Sender>,
    Body(new, _): Body<NewDevice>,
) -> Result<Json<AddedDevice>, Failed> {
    let client: ClientId = sender.parse().map_err(Error::internal)?;
    // Without `Web::run`, which would save the secret in its reply.
    let added = web.store.write(move |tx| add_device(tx, caller, &ways, client, new));
    let (id, secret) = added.await?;
    Ok(Json(AddedDevice { id, secret }))
}

/// Stop notifying a device.
#[utoipa::path(delete, path = "/v1/notifications/devices/{id}", tag = "notifications",
    params(("id" = DeviceId, Path)), responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<DeviceId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_device(tx, caller, id)).await
}

/// Send a notification to try it out.
#[utoipa::path(post, path = "/v1/notifications/devices/{id}/test", tag = "notifications",
    params(("id" = DeviceId, Path)), responses((status = 204)))]
async fn test(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<DeviceId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| test_device(tx, caller, id)).await
}

/// Choose what to hear about, for everything, a project or an agent.
#[utoipa::path(post, path = "/v1/notifications/choices", tag = "notifications", request_body = Choose,
    responses((status = 204)))]
async fn choice(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(Choose { scope, kind, wanted }, command): Body<Choose>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| choose(tx, caller, scope, kind, wanted)).await
}

/// Set the hours in which nothing is sent.
#[utoipa::path(post, path = "/v1/notifications/quiet-hours", tag = "notifications",
    request_body = SetQuietHours, responses((status = 204)))]
async fn quiet_hours(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(SetQuietHours { hours }, command): Body<SetQuietHours>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_quiet_hours(tx, caller, hours.as_ref())).await
}
