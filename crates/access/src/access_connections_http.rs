use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ConnectionId, Result};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_queries,
    commands::{
        add_connection::add_connection, change_connection::change_connection,
        remove_connection::remove_connection,
    },
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list, add)).routes(routes!(change, remove))
}

/// Its name, and all of its rights.
#[derive(Debug, Deserialize, ToSchema)]
struct ConnectionContent {
    name: String,
    rights: Rights,
}

#[derive(Debug, Serialize, ToSchema)]
struct AddedConnection {
    id: ConnectionId,
    /// Shown only this once.
    key: String,
}

/// List the agent systems outside Huxflux that can give work to your agents.
#[utoipa::path(get, path = "/v1/connections", tag = "connections",
    responses((status = 200, body = Snapshot<Vec<OutsideAgent>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<OutsideAgent>>>, Failed> {
    web.read(access_connections_queries::connections).await
}

/// Give an outside agent its own key and rights.
#[utoipa::path(post, path = "/v1/connections", tag = "connections", request_body = ConnectionContent,
    responses((status = 200, body = AddedConnection)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(ConnectionContent { name, rights }, _): Body<ConnectionContent>,
) -> Result<Json<AddedConnection>, Failed> {
    // Without `Web::run`, which would save the key itself.
    let (id, key) = web.store.write(move |tx| add_connection(tx, caller, &name, rights)).await?;
    Ok(Json(AddedConnection { id, key }))
}

/// Change its name and rights. They count at once, but agents that it has started keep what they can reach.
#[utoipa::path(put, path = "/v1/connections/{id}", tag = "connections", params(("id" = ConnectionId, Path)),
    request_body = ConnectionContent, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ConnectionId>,
    Body(ConnectionContent { name, rights }, command): Body<ConnectionContent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_connection(tx, caller, id, &name, rights)).await
}

/// Take back its key. What it asked for and isn't finished is stopped.
#[utoipa::path(delete, path = "/v1/connections/{id}", tag = "connections", params(("id" = ConnectionId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ConnectionId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_connection(tx, caller, id)).await
}
