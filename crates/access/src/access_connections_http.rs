use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ConnectionId, FileHash, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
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

/// Checks that the user has this file and that it is a picture, and keeps it for this connection.
pub type KeepPicture = fn(&mut Tx<'_>, FileHash, &str) -> Result<()>;

pub(crate) fn routes(keep_picture: KeepPicture) -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(change, remove))
        .layer(Extension(keep_picture))
}

/// Kept for good, because old messages still show it.
pub(crate) fn keep(
    tx: &mut Tx<'_>,
    keep_picture: KeepPicture,
    id: ConnectionId,
    picture: Option<FileHash>,
) -> Result<()> {
    picture.map_or(Ok(()), |picture| keep_picture(tx, picture, &format!("connection:{id}")))
}

/// How it is shown, and all of its rights. Tell the user that whoever can use this agent in its own system can do here
/// what these rights allow.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct ConnectionContent {
    pub(crate) name: String,
    /// The hash of a PNG, JPEG, GIF or WebP of at most 1 MB that was uploaded with `/v1/uploads`. Without one, it has none.
    pub(crate) picture: Option<FileHash>,
    pub(crate) rights: Rights,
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
    Extension(keep_picture): Extension<KeepPicture>,
    Body(ConnectionContent { name, picture, rights }, _): Body<ConnectionContent>,
) -> Result<Json<AddedConnection>, Failed> {
    // Without `Web::run`, which would save the key itself.
    let add = web.store.write(move |tx| {
        let (id, key) = add_connection(tx, caller, &name, picture, rights)?;
        keep(tx, keep_picture, id, picture)?;
        Ok((id, key))
    });
    let (id, key) = add.await?;
    Ok(Json(AddedConnection { id, key }))
}

/// Change its name, picture and rights. They count at once, but agents that it has started keep what they can reach.
#[utoipa::path(put, path = "/v1/connections/{id}", tag = "connections", params(("id" = ConnectionId, Path)),
    request_body = ConnectionContent, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(keep_picture): Extension<KeepPicture>,
    Id(id): Id<ConnectionId>,
    Body(ConnectionContent { name, picture, rights }, command): Body<ConnectionContent>,
) -> Result<Reply, Failed> {
    let change = move |tx: &mut Tx<'_>| {
        change_connection(tx, caller, id, &name, picture, rights)?;
        keep(tx, keep_picture, id, picture)
    };
    web.run(command, change).await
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
