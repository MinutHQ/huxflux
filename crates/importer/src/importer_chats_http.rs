use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ImportId, MachineId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{import_chats::import_chats, leave_out_chats::leave_out_chats},
    importer_chats_model::{
        ChatImport, ImportedChat, LeftOutChats, NewChats, SavedChats, WhichChats, WhichImported,
    },
    importer_chats_queries,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(saved))
        .routes(routes!(imported, pick, leave_out))
        .routes(routes!(imports))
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
#[utoipa::path(get, path = "/v1/import/chats", tag = "import", params(WhichImported),
    responses((status = 200, body = Snapshot<Vec<ImportedChat>>)))]
async fn imported(
    State(web): State<Web>,
    Query(which): Query<WhichImported>,
) -> Result<Json<Snapshot<Vec<ImportedChat>>>, Failed> {
    web.read(move |connection| importer_chats_queries::imported_chats(connection, &which)).await
}

/// List what the user imported, the newest first, and how far each is. All chats that were picked together are one.
#[utoipa::path(get, path = "/v1/import/chats/imports", tag = "import",
    responses((status = 200, body = Snapshot<Vec<ChatImport>>)))]
async fn imports(State(web): State<Web>) -> Result<Json<Snapshot<Vec<ChatImport>>>, Failed> {
    web.read(importer_chats_queries::chat_imports).await
}

/// Take chats back that wait or failed: all of an import, or one. Those that are here already stay.
#[utoipa::path(delete, path = "/v1/import/chats", tag = "import", params(LeftOutChats),
    responses((status = 204)))]
async fn leave_out(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Query(which): Query<LeftOutChats>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| leave_out_chats(tx, caller, &which)).await
}

/// Import chats from the list of a machine, in the background. Each becomes an agent that goes on with the user's next
/// message, and `import.chat_changed` tells about it. None is imported twice, unless its agent was deleted.
#[utoipa::path(post, path = "/v1/import/chats", tag = "import", request_body = NewChats,
    responses((status = 200, body = Created<ImportId>)))]
async fn pick(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewChats>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: import_chats(tx, caller, new)? })).await
}
