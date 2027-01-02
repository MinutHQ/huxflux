use std::time::Duration;

use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, MachineId, RepositoryId, Result};
use huxflux_machines::{Live, machines};
use huxflux_policy::Caller;
use huxflux_protocol::{LIST_LINES, LineList, ListLines};
use huxflux_web::{Failed, Id, Query, Web};
use huxflux_workspaces::{check_folder_there, repository, source, unknown_source};
use rusqlite::Connection;
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

/// It may have to ask where the repository is.
const PATIENCE: Duration = Duration::from_secs(30);
const USUAL: usize = 100;
const LONGEST_TEXT: usize = 1024;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(lines)).routes(routes!(lines_before))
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

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct WantedBefore {
    /// Who to ask. Needed for a folder. Without one, any machine that is connected.
    machine: Option<MachineId>,
    /// The address of the repository.
    url: Option<String>,
    /// The full path of a copy on that machine. It is used instead of the address if it exists.
    folder: Option<String>,
    /// What the name has to contain.
    #[serde(default)]
    text: String,
    /// At most 500, and 100 without it.
    limit: Option<usize>,
}

/// List the lines of a repository where work can start, such as its branches. They come from the machine's copy, which
/// can be old. Without one, the repository itself is asked, which can fail with `repository_unreachable`.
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
    let choose = move |connection: &Connection| {
        let machine = machine.map_or_else(|| best_machine(connection, id), Ok)?;
        Ok((machine, source(connection, machine, id)?))
    };
    let (machine, repository) = web.store.read(choose).await?;
    Ok(Json(ask(&live, machine, ListLines { repository, fetch, text, limit: limit.unwrap_or(USUAL) }).await?))
}

/// List the lines of a repository that isn't added yet, to choose its `base` while adding it.
///
/// Fails with `folder_missing`, `folder_closed` or `repository_unreachable`.
#[utoipa::path(get, path = "/v1/lines", tag = "workbench", params(WantedBefore),
    responses((status = 200, body = LineList)))]
async fn lines_before(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Query(wanted): Query<WantedBefore>,
) -> Result<Json<LineList>, Failed> {
    caller.require_user()?;
    let WantedBefore { machine, url, folder, text, limit } = wanted;
    let repository = unknown_source(url.as_deref(), folder.as_deref())?;
    let machine = match (machine, &folder) {
        (Some(machine), Some(folder)) => {
            // An address still works without the folder.
            if url.is_none() {
                check_folder_there(&live, machine, folder).await?;
            }
            machine
        }
        (Some(machine), None) => machine,
        (None, Some(_)) => {
            return Err(Error::invalid("no_machine", "Say which machine has the folder.").into());
        }
        (None, None) => web.store.read(|connection| first_connected(connection, |_| true, |_| false)).await?,
    };
    let content = ListLines { repository, fetch: false, text, limit: limit.unwrap_or(USUAL) };
    Ok(Json(ask(&live, machine, content).await?))
}

async fn ask(live: &Live, machine: MachineId, content: ListLines) -> Result<LineList> {
    if content.text.len() > LONGEST_TEXT {
        return Err(Error::invalid("invalid_text", "This is too long for a name."));
    }
    live.ask(machine, LIST_LINES, &content, PATIENCE).await
}

fn best_machine(connection: &Connection, id: RepositoryId) -> Result<MachineId> {
    let known = repository(connection, id)?;
    let has_folder = |id: &MachineId| known.folders.iter().any(|one| one.machine == *id);
    first_connected(connection, |id| known.url.is_some() || has_folder(id), has_folder)
}

fn first_connected(
    connection: &Connection,
    is_usable: impl Fn(&MachineId) -> bool,
    is_better: impl Fn(&MachineId) -> bool,
) -> Result<MachineId> {
    let connected = machines(connection)?.into_iter().filter(|machine| machine.connected);
    let usable = connected.map(|machine| machine.id).filter(is_usable);
    usable.min_by_key(|id| !is_better(id)).ok_or_else(|| {
        let text = "No machine that is connected can say it. Connect one that has the repository.";
        Error::conflict("machine_not_connected", text)
    })
}
