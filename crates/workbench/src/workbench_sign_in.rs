//! Terminals in which the user signs in to a coding agent. They belong to a machine and not to a workspace.

use std::convert::Infallible;

use axum::{
    Extension, Json,
    extract::{FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, request::Parts},
    response::sse::{Event as Frame, Sse},
};
use futures_util::Stream;
use huxflux_kernel::{Account, Error, MachineId, Result, TerminalId};
use huxflux_machines::{Live, check_account};
use huxflux_policy::Caller;
use huxflux_protocol::{
    CLOSE_TERMINAL, LIST_TERMINALS, ListTerminals, OPEN_SIGN_IN, OpenSignIn, RESIZE_TERMINAL, ResizeTerminal,
    Terminal, TerminalPlace, TerminalSize, WRITE_TERMINAL, WriteTerminal,
};
use huxflux_web::{Body, Failed, Id, Query, Sender, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    workbench_follow::{TerminalNews, follow},
    workbench_place::{PATIENCE, id},
    workbench_terminals::{Known, TerminalInput, checked},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(open))
        .routes(routes!(list))
        .routes(routes!(close))
        .routes(routes!(input))
        .routes(routes!(resize))
        .routes(routes!(output))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = HarnessSignIn)]
struct SignIn {
    harness: String,
    /// Without one, the login that is there already, or that the harness makes at its normal place.
    #[serde(default)]
    account: Account,
    size: TerminalSize,
}

/// A terminal that a request is about. Only the user gets one of these.
struct One {
    live: Live,
    machine: MachineId,
    at: TerminalPlace,
}

/// Sign in to a coding agent, with its own command in a terminal on the machine. What it asks is for the user. The login
/// stays on that machine, and Huxflux doesn't read it.
#[utoipa::path(post, path = "/v1/machines/{id}/sign-in", tag = "workbench", request_body = SignIn,
    params(("id" = MachineId, Path)), responses((status = 200, body = Terminal)))]
async fn open(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
    Body(SignIn { harness, account, size }, _): Body<SignIn>,
) -> Result<Json<Terminal>, Failed> {
    caller.require_user()?;
    let name = harness.clone();
    web.store.read(move |connection| check_account(connection, machine, &name, account)).await?;
    let content = OpenSignIn { id: TerminalId::generate(), harness, account, size: checked(size)? };
    Ok(Json(live.ask(machine, OPEN_SIGN_IN, &content, PATIENCE).await?))
}

/// List the terminals of a machine in which the user signs in to a coding agent, oldest first.
#[utoipa::path(get, path = "/v1/machines/{id}/terminals", tag = "workbench", params(("id" = MachineId, Path)),
    responses((status = 200, body = Snapshot<Vec<Terminal>>)))]
async fn list(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(machine): Id<MachineId>,
) -> Result<Json<Snapshot<Vec<Terminal>>>, Failed> {
    caller.require_user()?;
    web.look(live.ask(machine, LIST_TERMINALS, &ListTerminals { workspace: None }, PATIENCE)).await
}

/// End a terminal of a machine.
#[utoipa::path(delete, path = "/v1/machines/{id}/terminals/{terminal}", tag = "workbench",
    params(("id" = MachineId, Path), ("terminal" = TerminalId, Path)), responses((status = 204)))]
async fn close(One { live, machine, at }: One) -> Result<StatusCode, Failed> {
    live.ask::<()>(machine, CLOSE_TERMINAL, &at, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Type into a terminal of a machine, as into one of a workspace.
#[utoipa::path(post, path = "/v1/machines/{id}/terminals/{terminal}/input", tag = "workbench",
    params(("id" = MachineId, Path), ("terminal" = TerminalId, Path)), request_body = TerminalInput,
    responses((status = 204)))]
async fn input(
    One { live, machine, at }: One,
    Body(input, _): Body<TerminalInput>,
) -> Result<StatusCode, Failed> {
    let content = WriteTerminal { place: at, text: input.checked()? };
    live.ask::<()>(machine, WRITE_TERMINAL, &content, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tell a terminal of a machine how large it is shown.
#[utoipa::path(post, path = "/v1/machines/{id}/terminals/{terminal}/size", tag = "workbench",
    params(("id" = MachineId, Path), ("terminal" = TerminalId, Path)), request_body = TerminalSize,
    responses((status = 204)))]
async fn resize(
    One { live, machine, at }: One,
    Body(size, _): Body<TerminalSize>,
) -> Result<StatusCode, Failed> {
    let content = ResizeTerminal { place: at, size: checked(size)? };
    live.ask::<()>(machine, RESIZE_TERMINAL, &content, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Follow what a terminal of a machine prints, as for one of a workspace.
#[utoipa::path(get, path = "/v1/machines/{id}/terminals/{terminal}/output", tag = "workbench",
    params(("id" = MachineId, Path), ("terminal" = TerminalId, Path), Known),
    responses((status = 200, body = TerminalNews, content_type = "text/event-stream")))]
async fn output(
    State(web): State<Web>,
    Extension(sender): Extension<Sender>,
    One { live, machine, at }: One,
    Query(known): Query<Known>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Frame, Infallible>>>, Failed> {
    Ok(follow(web, sender, (live, machine), at, known.or_resumed(&headers)).await?)
}

impl FromRequestParts<Web> for One {
    type Rejection = Failed;

    async fn from_request_parts(parts: &mut Parts, web: &Web) -> Result<Self, Failed> {
        let Path((machine, terminal)): Path<(String, String)> = Path::from_request_parts(parts, web)
            .await
            .map_err(|_| Error::invalid("invalid_id", "Not an ID."))?;
        let Extension(live) = Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        let Extension(caller): Extension<Caller> =
            Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        caller.require_user()?;
        let at = TerminalPlace { workspace: None, terminal: id(&terminal)? };
        Ok(Self { live, machine: id(&machine)?, at })
    }
}
