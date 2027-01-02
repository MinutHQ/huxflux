use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_plugin::add_plugin, approve_plugin::approve_plugin, change_plugin::change_plugin,
        decline_plugin::decline_plugin, remove_plugin::remove_plugin,
    },
    plugins_id::PluginId,
    plugins_model::{AddPlugin, Approval, Plugin, PluginChange},
    plugins_queries,
    plugins_running::Plugins,
};

/// These need an `Extension` with the hub's `Plugins`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(change, remove))
        .routes(routes!(approve))
        .routes(routes!(decline))
}

/// Get all plugins.
#[utoipa::path(get, path = "/v1/plugins", tag = "plugins",
    responses((status = 200, body = Snapshot<Vec<Plugin>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Plugin>>>, Failed> {
    web.read(plugins_queries::plugins).await
}

/// Install a plugin, or update the one with the same ID. If it is new or asks for more access than before, it waits for
/// approval and nothing of it runs.
#[utoipa::path(post, path = "/v1/plugins", tag = "plugins", request_body = AddPlugin,
    responses((status = 200, body = Created<String>)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(plugins): Extension<Plugins>,
    Body(new, command): Body<AddPlugin>,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let copied = plugins.copy(new.from).await?;
    let new = copied.new.clone();
    web.run(command, move |tx| Ok(Created { id: add_plugin(tx, caller, new)? })).await
}

/// Turn a plugin on or off, choose which agents get its tools, or give it keys.
#[utoipa::path(post, path = "/v1/plugins/{id}", tag = "plugins", params(("id" = String, Path)),
    request_body = PluginChange, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PluginId>,
    Body(new, command): Body<PluginChange>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_plugin(tx, caller, &id, &new)).await
}

/// Remove a plugin with its keys and everything it saved.
#[utoipa::path(delete, path = "/v1/plugins/{id}", tag = "plugins", params(("id" = String, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PluginId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_plugin(tx, caller, &id)).await
}

/// Approve what waits, after the user has seen everything it can reach. It starts at once.
#[utoipa::path(post, path = "/v1/plugins/{id}/approve", tag = "plugins", params(("id" = String, Path)),
    request_body = Approval, responses((status = 204)))]
async fn approve(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PluginId>,
    Body(new, command): Body<Approval>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| approve_plugin(tx, caller, &id, &new)).await
}

/// Refuse what waits for approval. An earlier version goes on.
#[utoipa::path(delete, path = "/v1/plugins/{id}/waiting", tag = "plugins", params(("id" = String, Path)),
    responses((status = 204)))]
async fn decline(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PluginId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| decline_plugin(tx, caller, &id)).await
}
