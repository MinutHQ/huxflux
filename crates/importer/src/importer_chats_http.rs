use axum::{Extension, Json, extract::State};
use huxflux_kernel::MachineId;
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Id, Query, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::import_chats::import_chats,
    importer_chats_model::{ImportedChat, NewChats, SavedChats, WhichChats},
    importer_chats_queries,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(saved)).routes(routes!(imported, pick))
}

/// List the chats that a coding agent has saved on a machine, except those of this hub. Fails with `not_supported` if it
/// can't list them, and with `sign_in_required` if it wants a login first.
#[utoipa::path(get, path = "/v1/machines/{id}/chats", tag = "import",
    params(("id" = MachineId, Path), WhichChats), responses((status = 200, body = Snapshot<SavedChats>)))]
async fn saved(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
    Query(which): Query<WhichChats>,
) -> Result<Json<Snapshot<SavedChats>>, Failed> {
    caller.require_user()?;
    web.look(importer_chats_queries::saved_chats(&web.store, &live, machine, which)).await
}

/// List the chats that the user picked to import, the newest first.
#[utoipa::path(get, path = "/v1/import/chats", tag = "import",
    responses((status = 200, body = Snapshot<Vec<ImportedChat>>)))]
async fn imported(State(web): State<Web>) -> Result<Json<Snapshot<Vec<ImportedChat>>>, Failed> {
    web.read(importer_chats_queries::imported_chats).await
}

/// Import chats from the list of a machine, in the background. Each becomes an agent that goes on with the user's next
/// message, and `import.chat_changed` tells about it. None is imported twice, unless its agent was deleted.
#[utoipa::path(post, path = "/v1/import/chats", tag = "import", request_body = NewChats,
    responses((status = 204)))]
async fn pick(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewChats>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| import_chats(tx, caller, new)).await
}
