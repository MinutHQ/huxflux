use axum::{Extension, Json, extract::State};
use huxflux_kernel::SandboxId;
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        create_sandbox::create_sandbox,
        decide_unknown::keep_unknown,
        remove_sandbox::remove_sandbox,
        run_sandbox::run_sandbox,
        set_pause::set_pause,
        set_saving::{set_saving, set_saving_for_all},
    },
    sandboxes_kind::Kinds,
    sandboxes_model::{KindInfo, NewSandbox, Overview},
    sandboxes_queries::{sandboxes, unknown_sandboxes},
    sandboxes_saving::{Saving, SavingChoice, saving},
};

/// These need `require_client` and an `Extension` with the hub's `Kinds`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(overview, create))
        .routes(routes!(start))
        .routes(routes!(stop))
        .routes(routes!(pause))
        .routes(routes!(choose_saving_for_all))
        .routes(routes!(choose_saving))
        .routes(routes!(remove))
        .routes(routes!(keep))
}

/// List the sandboxes, and the kinds that this hub can make.
#[utoipa::path(get, path = "/v1/sandboxes", tag = "sandboxes",
    responses((status = 200, body = Snapshot<Overview>)))]
async fn overview(
    State(web): State<Web>,
    Extension(known): Extension<Kinds>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    let mut kinds = Vec::new();
    for kind in known.all() {
        let problem = kind.check().await.err();
        let abilities = kind.abilities();
        kinds.push(KindInfo {
            name: kind.name().into(),
            title: kind.title().into(),
            problem,
            isolation: abilities.isolation,
            cannot: abilities.missing(),
            longest_minutes: abilities.longest_minutes,
            can_pause: abilities.can_pause(),
        });
    }
    web.read(move |connection| {
        let (sandboxes, unknown) = (sandboxes(connection)?, unknown_sandboxes(connection)?);
        Ok(Overview { kinds, sandboxes, unknown, saving: saving(connection)? })
    })
    .await
}

/// Make a sandbox. It becomes a machine for agents that have this kind of isolation as their limit.
#[utoipa::path(post, path = "/v1/sandboxes", tag = "sandboxes", request_body = NewSandbox,
    responses((status = 200, body = Created<SandboxId>)))]
async fn create(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(kinds): Extension<Kinds>,
    Body(new, command): Body<NewSandbox>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: create_sandbox(tx, caller, &kinds, new)? })).await
}

/// Start a sandbox, or give one that runs its full time again.
#[utoipa::path(post, path = "/v1/sandboxes/{id}/start", tag = "sandboxes",
    params(("id" = SandboxId, Path)), responses((status = 204)))]
async fn start(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<SandboxId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| run_sandbox(tx, caller, id, true)).await
}

/// Stop a sandbox and its agents. Its files stay if its kind keeps them.
#[utoipa::path(post, path = "/v1/sandboxes/{id}/stop", tag = "sandboxes",
    params(("id" = SandboxId, Path)), responses((status = 204)))]
async fn stop(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<SandboxId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| run_sandbox(tx, caller, id, false)).await
}

#[derive(Debug, Deserialize, ToSchema)]
struct PauseAfter {
    /// Between 10 and 1440, or `null` for never.
    minutes: Option<u32>,
}

/// Choose after how many minutes without any work a sandbox is paused. Work for it starts it again by itself.
#[utoipa::path(put, path = "/v1/sandboxes/{id}/pause", tag = "sandboxes", request_body = PauseAfter,
    params(("id" = SandboxId, Path)), responses((status = 204)))]
async fn pause(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(kinds): Extension<Kinds>,
    Id(id): Id<SandboxId>,
    Body(PauseAfter { minutes }, command): Body<PauseAfter>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_pause(tx, caller, &kinds, id, minutes)).await
}

/// Choose what happens to unfinished work in all sandboxes that have no choice of their own.
#[utoipa::path(put, path = "/v1/sandboxes/saving", tag = "sandboxes", request_body = Saving,
    responses((status = 204)))]
async fn choose_saving_for_all(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(saving, command): Body<Saving>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_saving_for_all(tx, caller, saving)).await
}

/// Choose what happens to unfinished work in one sandbox.
#[utoipa::path(put, path = "/v1/sandboxes/{id}/saving", tag = "sandboxes", request_body = SavingChoice,
    params(("id" = SandboxId, Path)), responses((status = 204)))]
async fn choose_saving(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<SandboxId>,
    Body(saving, command): Body<SavingChoice>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_saving(tx, caller, id, saving)).await
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Removal {
    /// Delete it at once, whatever the user chose for saving.
    #[serde(default)]
    discard_work: bool,
}

/// Delete a sandbox with everything in it. It is listed until nothing of it is left.
/// If the user chose that a delete saves first, `at_risk` says why it stays when that fails. An unknown one needs
/// `discard_work`.
#[utoipa::path(delete, path = "/v1/sandboxes/{id}", tag = "sandboxes", params(("id" = SandboxId, Path), Removal),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<SandboxId>,
    Query(removal): Query<Removal>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_sandbox(tx, caller, id, removal.discard_work)).await
}

/// Leave a sandbox that this hub doesn't know as it is, and don't ask about it again.
#[utoipa::path(post, path = "/v1/sandboxes/{id}/keep", tag = "sandboxes",
    params(("id" = SandboxId, Path)), responses((status = 204)))]
async fn keep(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<SandboxId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| keep_unknown(tx, caller, id)).await
}
