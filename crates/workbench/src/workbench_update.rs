use std::time::Duration;

use axum::{Extension, Json, extract::State};
use huxflux_agents::{agent_in, had_turn};
use huxflux_kernel::{Error, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{UPDATE_WORK, UpdateWith, UpdateWork, UpdatedWork};
use huxflux_web::{Body, Failed, Id, Web};
use huxflux_workspaces::source_control;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::Place;

/// The machine gives up on a slow network before that.
const UPDATE: Duration = Duration::from_secs(150);

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(update))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewUpdate {
    /// Without it, what the user chose in `/v1/source-control`.
    with: Option<UpdateWith>,
}

/// Bring the newest work of the line where a workspace began into it, as the user.
///
/// Conflicts change nothing. Everything must be committed, and the agent must not be working. It is safe to repeat.
#[utoipa::path(post, path = "/v1/workspaces/{id}/update", tag = "workbench",
    params(("id" = WorkspaceId, Path)), request_body = NewUpdate,
    responses((status = 200, body = UpdatedWork)))]
async fn update(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(NewUpdate { with }, _): Body<NewUpdate>,
) -> Result<Json<UpdatedWork>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    let now_ms = web.store.clock.now().as_millisecond();
    let read = web.store.read(move |connection| {
        let works = match agent_in(connection, id)? {
            Some(agent) => had_turn(connection, agent, now_ms, now_ms)?,
            None => false,
        };
        if works {
            let text = "The agent is working on these files. Wait until it is done, or stop it first.";
            return Err(Error::conflict("agent_working", text));
        }
        Ok(source_control(connection)?.update_with)
    });
    let preferred = read.await?;
    place.wake(&web).await?;
    let content = UpdateWork { workspace: id, with: with.unwrap_or(preferred) };
    Ok(Json(place.ask(UPDATE_WORK, &content, UPDATE).await?))
}
