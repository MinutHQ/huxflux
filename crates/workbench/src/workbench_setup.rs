use axum::{Extension, extract::State};
use huxflux_agents::{agent_in, reach};
use huxflux_kernel::WorkspaceId;
use huxflux_policy::Caller;
use huxflux_web::{Command, Failed, Id, Reply, Web};
use huxflux_workspaces::run_setup;
use utoipa_axum::{router::OpenApiRouter, routes};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(run))
}

/// Run the setup script of the repository again, as it is now. `workspace.setup_changed` events follow.
#[utoipa::path(post, path = "/v1/workspaces/{id}/setup/run", tag = "workbench",
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn run(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| {
        caller.require_user()?;
        let agent = agent_in(tx.connection(), id)?;
        let limits = agent.map(|agent| reach(tx.connection(), agent)).transpose()?;
        run_setup(tx, id, limits.unwrap_or_default())
    })
    .await
}
