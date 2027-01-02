use std::time::Duration;

use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, MachineId, RepositoryId, Result};
use huxflux_machines::{Live, machines};
use huxflux_policy::Caller;
use huxflux_protocol::{LIST_LINES, LineList, ListLines};
use huxflux_web::{Failed, Id, Query, Web};
use huxflux_workspaces::{repository, source};
use rusqlite::Connection;
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

/// It may have to ask where the repository is.
const PATIENCE: Duration = Duration::from_secs(30);
const USUAL: usize = 100;
const LONGEST_TEXT: usize = 1024;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(lines))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Wanted {
    /// Who to ask. Without one, a connected machine that has a folder for the repository, or else any other.
    machine: Option<MachineId>,
    /// What the name has to contain.
    #[serde(default)]
    text: String,
    /// At most 500, and 100 without it.
    limit: Option<usize>,
    /// Get what is new first. That takes longer and needs a connection.
    #[serde(default)]
    fetch: bool,
}

/// List the lines of a repository where work can start, such as its branches. They come from the machine's copy, which
/// can be older than the repository. Without a copy, the machine asks where the repository is, and it fails with
/// `repository_unreachable` if that doesn't work.
#[utoipa::path(get, path = "/v1/repositories/{id}/lines", tag = "workbench",
    params(("id" = RepositoryId, Path), Wanted), responses((status = 200, body = LineList)))]
async fn lines(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<LineList>, Failed> {
    caller.require_user()?;
    let Wanted { machine, text, limit, fetch } = wanted;
    if text.len() > LONGEST_TEXT {
        return Err(Error::invalid("invalid_text", "This is too long for a name.").into());
    }
    let choose = move |connection: &Connection| {
        let machine = machine.map_or_else(|| best_machine(connection, id), Ok)?;
        Ok((machine, source(connection, machine, id)?))
    };
    let (machine, repository) = web.store.read(choose).await?;
    let content = ListLines { repository, fetch, text, limit: limit.unwrap_or(USUAL) };
    Ok(Json(live.ask(machine, LIST_LINES, &content, PATIENCE).await?))
}

fn best_machine(connection: &Connection, id: RepositoryId) -> Result<MachineId> {
    let known = repository(connection, id)?;
    let has_folder = |id: &MachineId| known.folders.iter().any(|one| one.machine == *id);
    let connected = machines(connection)?.into_iter().filter(|machine| machine.connected);
    let mut connected: Vec<_> = connected.map(|machine| machine.id).collect();
    connected.sort_by_key(|id| !has_folder(id));
    let usable = connected.into_iter().find(|id| known.url.is_some() || has_folder(id));
    usable.ok_or_else(|| {
        let text = "No machine that is connected can say it. Connect one that has the repository.";
        Error::conflict("machine_not_connected", text)
    })
}
