//! The user's Chrome on one of their computers, which that computer's runner answers for. Nothing is saved here.

use std::time::Duration;

use axum::{Extension, Json, extract::State, http::StatusCode};
use huxflux_kernel::{Error, MachineId, Result};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{CHROME_STATE, CONNECT_CHROME, ChromeCode, ChromeState, FORGET_CHROME};
use huxflux_sandboxes::is_sandbox;
use huxflux_web::{Failed, Id, Snapshot, Web};
use serde::{Serialize, de::DeserializeOwned};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

const PATIENCE: Duration = Duration::from_secs(20);

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_state, disconnect)).routes(routes!(make_code))
}

#[derive(Debug, Serialize, ToSchema)]
struct ChromeInfo {
    state: ChromeState,
}

async fn ask<T: DeserializeOwned>(
    web: &Web,
    live: &Live,
    caller: Caller,
    machine: MachineId,
    kind: &'static str,
) -> Result<T> {
    caller.require_user()?;
    if web.store.read(move |connection| is_sandbox(connection, machine)).await? {
        let text = "This is a sandbox. Your Chrome is on one of your computers.";
        return Err(Error::conflict("chrome_missing", text));
    }
    live.ask(machine, kind, &(), PATIENCE).await
}

/// Get whether your Chrome on this computer is connected with Huxflux.
#[utoipa::path(get, path = "/v1/machines/{id}/chrome", tag = "chrome", params(("id" = MachineId, Path)),
    responses((status = 200, body = Snapshot<ChromeInfo>)))]
async fn get_state(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
) -> Result<Json<Snapshot<ChromeInfo>>, Failed> {
    web.look(async { Ok(ChromeInfo { state: ask(&web, &live, caller, machine, CHROME_STATE).await? }) }).await
}

/// Disconnect your Chrome. The tabs of agents close, and it needs a new code to connect again.
#[utoipa::path(delete, path = "/v1/machines/{id}/chrome", tag = "chrome", params(("id" = MachineId, Path)),
    responses((status = 204)))]
async fn disconnect(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
) -> Result<StatusCode, Failed> {
    ask::<()>(&web, &live, caller, machine, FORGET_CHROME).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Get a code that connects the extension in your Chrome with this computer. It works once, and for a few minutes.
///
/// If a Chrome is connected already, it stays until the code was used.
#[utoipa::path(post, path = "/v1/machines/{id}/chrome/code", tag = "chrome", params(("id" = MachineId, Path)),
    responses((status = 200, body = ChromeCode)))]
async fn make_code(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
) -> Result<Json<ChromeCode>, Failed> {
    Ok(Json(ask(&web, &live, caller, machine, CONNECT_CHROME).await?))
}
