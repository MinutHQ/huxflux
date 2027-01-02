use std::convert::Infallible;

use axum::{
    Extension, Json,
    extract::{FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, request::Parts},
    response::sse::{Event as Frame, Sse},
};
use futures_util::Stream;
use huxflux_kernel::{Error, Result, TerminalId, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{
    CLOSE_TERMINAL, LIST_TERMINALS, Limits, ListTerminals, OPEN_TERMINAL, OpenTerminal, RESIZE_TERMINAL,
    ResizeTerminal, RunsIn, Terminal, TerminalPlace, TerminalSize, WRITE_TERMINAL, WriteTerminal,
};
use huxflux_web::{Failed, Id, Query, Sender, Snapshot, Web};
use huxflux_workspaces::run_script_in;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    workbench_follow::{TerminalNews, follow},
    workbench_place::{PATIENCE, Place, id},
};

const LONGEST_INPUT: usize = 64 * 1024;
const LARGEST_SIDE: u16 = 1000;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, open))
        .routes(routes!(close))
        .routes(routes!(input))
        .routes(routes!(resize))
        .routes(routes!(output))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewTerminal {
    size: TerminalSize,
    #[serde(default)]
    reach: Reach,
    #[serde(default)]
    runs: Runs,
}

/// What starts in the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Runs {
    #[default]
    Shell,
    /// The run script of the repository, as it is now. It ends with the terminal.
    RunScript,
}

/// What programs in the terminal can reach.
#[derive(Clone, Copy, Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Reach {
    /// The same as the agent of this workspace. Fails if its machine can't limit programs like that.
    #[default]
    Agent,
    /// Everything that the user's account can, as in a terminal of their own. In a sandbox, everything in there.
    Everything,
}

impl Reach {
    fn limits(self, of_agent: Limits) -> Limits {
        match self {
            Self::Agent => of_agent,
            Self::Everything => Limits::full(RunsIn::Machine),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct TerminalInput {
    /// As a terminal sends it: Enter is `\r`, and Ctrl-C is `\u0003`.
    text: String,
}

impl TerminalInput {
    pub(crate) fn checked(self) -> Result<String> {
        if self.text.len() > LONGEST_INPUT {
            return Err(Error::invalid("input_too_long", "Send at most 64 KiB at once."));
        }
        Ok(self.text)
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct Known {
    /// The last `id` you have. Without it, everything that is kept is sent.
    after: Option<u64>,
}

impl Known {
    /// Browsers send a header themselves when they reconnect, and it is newer than what is in the address.
    pub(crate) fn or_resumed(self, headers: &HeaderMap) -> u64 {
        let resumed = headers.get("last-event-id").and_then(|id| id.to_str().ok()?.parse().ok());
        resumed.or(self.after).unwrap_or(0)
    }
}

/// The terminal that a request is about.
struct One {
    place: Place,
    at: TerminalPlace,
}

/// List the terminals of a workspace, oldest first. They end with the runner on their machine.
#[utoipa::path(get, path = "/v1/workspaces/{id}/terminals", tag = "workbench",
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Snapshot<Vec<Terminal>>)))]
async fn list(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(workspace): Id<WorkspaceId>,
) -> Result<Json<Snapshot<Vec<Terminal>>>, Failed> {
    let place = Place::find(&web, live, caller, workspace).await?;
    web.look(place.ask(LIST_TERMINALS, &ListTerminals { workspace: Some(workspace) }, PATIENCE)).await
}

/// Open a terminal in the folder of a workspace, for a shell or for the run script of the repository.
///
/// Opening a second one with the run script starts it a second time, so show the one that is open instead.
#[utoipa::path(post, path = "/v1/workspaces/{id}/terminals", tag = "workbench", request_body = NewTerminal,
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Terminal)))]
async fn open(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(workspace): Id<WorkspaceId>,
    body: huxflux_web::Body<NewTerminal>,
) -> Result<Json<Terminal>, Failed> {
    let huxflux_web::Body(NewTerminal { size, reach, runs }, _) = body;
    let place = Place::find(&web, live, caller, workspace).await?;
    let script = if runs == Runs::RunScript {
        let found = web.store.read(move |connection| run_script_in(connection, workspace)).await?;
        Some(found.ok_or_else(|| {
            Error::conflict("no_run_script", "Write a run script for this repository first.")
        })?)
    } else {
        None
    };
    place.wake(&web).await?;
    let limits = reach.limits(place.limits.clone());
    let content =
        OpenTerminal { id: TerminalId::generate(), workspace, script, limits, size: checked(size)? };
    Ok(Json(place.ask(OPEN_TERMINAL, &content, PATIENCE).await?))
}

/// End a terminal and what runs in it.
#[utoipa::path(delete, path = "/v1/workspaces/{id}/terminals/{terminal}", tag = "workbench",
    params(("id" = WorkspaceId, Path), ("terminal" = TerminalId, Path)), responses((status = 204)))]
async fn close(One { place, at }: One) -> Result<StatusCode, Failed> {
    place.ask::<()>(CLOSE_TERMINAL, &at, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Type into a terminal. Send one request at a time, or they can arrive in another order.
#[utoipa::path(post, path = "/v1/workspaces/{id}/terminals/{terminal}/input", tag = "workbench",
    params(("id" = WorkspaceId, Path), ("terminal" = TerminalId, Path)), request_body = TerminalInput,
    responses((status = 204)))]
async fn input(
    State(web): State<Web>,
    One { place, at }: One,
    body: huxflux_web::Body<TerminalInput>,
) -> Result<StatusCode, Failed> {
    let huxflux_web::Body(input, _) = body;
    let text = input.checked()?;
    place.note_use(&web);
    place.ask::<()>(WRITE_TERMINAL, &WriteTerminal { place: at, text }, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tell a terminal how large it is shown.
#[utoipa::path(post, path = "/v1/workspaces/{id}/terminals/{terminal}/size", tag = "workbench",
    params(("id" = WorkspaceId, Path), ("terminal" = TerminalId, Path)), request_body = TerminalSize,
    responses((status = 204)))]
async fn resize(One { place, at }: One, body: huxflux_web::Body<TerminalSize>) -> Result<StatusCode, Failed> {
    let huxflux_web::Body(size, _) = body;
    place.ask::<()>(RESIZE_TERMINAL, &ResizeTerminal { place: at, size: checked(size)? }, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Follow what a terminal prints, as Server-Sent Events named `output` and `ended`. Reconnect with the last `id`.
/// If `from` isn't that number, what came in between is no longer kept, so clear the screen first.
#[utoipa::path(get, path = "/v1/workspaces/{id}/terminals/{terminal}/output", tag = "workbench",
    params(("id" = WorkspaceId, Path), ("terminal" = TerminalId, Path), Known),
    responses((status = 200, body = TerminalNews, content_type = "text/event-stream")))]
async fn output(
    State(web): State<Web>,
    Extension(sender): Extension<Sender>,
    One { place, at }: One,
    Query(known): Query<Known>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Frame, Infallible>>>, Failed> {
    Ok(follow(web, sender, place.machine()?, at, known.or_resumed(&headers)).await?)
}

impl FromRequestParts<Web> for One {
    type Rejection = Failed;

    async fn from_request_parts(parts: &mut Parts, web: &Web) -> Result<Self, Failed> {
        let Path((workspace, terminal)): Path<(String, String)> = Path::from_request_parts(parts, web)
            .await
            .map_err(|_| Error::invalid("invalid_id", "Not an ID."))?;
        let Extension(live) = Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        let Extension(caller) = Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        let place = Place::find(web, live, caller, id(&workspace)?).await?;
        let at = TerminalPlace { workspace: Some(place.id), terminal: id(&terminal)? };
        Ok(Self { place, at })
    }
}

pub(crate) fn checked(size: TerminalSize) -> Result<TerminalSize> {
    let fits = |side: u16| (1..=LARGEST_SIDE).contains(&side);
    if fits(size.columns) && fits(size.rows) {
        return Ok(size);
    }
    Err(Error::invalid("invalid_size", "A terminal has 1 to 1000 columns and rows."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_users_own_words_give_a_terminal_more_than_the_agent_has() {
        let limits = |reach: &str| {
            let text = format!(r#"{{ "size": {{ "columns": 80, "rows": 24 }}{reach} }}"#);
            let new: NewTerminal = serde_json::from_str(&text).unwrap();
            new.reach.limits(Limits::default())
        };
        assert_ne!(Limits::default(), Limits::full(RunsIn::Machine));
        for reach in ["", r#", "reach": "agent""#] {
            assert_eq!(limits(reach), Limits::default(), "{reach}");
        }
        assert_eq!(limits(r#", "reach": "everything""#), Limits::full(RunsIn::Machine));
    }
}
