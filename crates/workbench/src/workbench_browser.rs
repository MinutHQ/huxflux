//! The browser of an agent, as its user sees and uses it. Each request brings the newest picture, so a slow client
//! skips pictures by itself, and one that disappeared is noticed because it stops asking.

use std::time::Duration;

use axum::{
    Extension, Json,
    extract::{FromRequestParts, State},
    http::{StatusCode, request::Parts},
};
use huxflux_access::until_removed;
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{
    Control, LEAVE_SCREEN, Screen, ScreenInput, ScreenPlace, ScreenState, TAKE_SCREEN, USE_SCREEN, UseScreen,
    WATCH_SCREEN, WatchScreen,
};
use huxflux_web::{Failed, Id, Query, Sender, Web};
use serde::Deserialize;
use tokio::time::sleep;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::{PATIENCE, Place, SANDBOX_WAKING, id};

/// How long to wait for something new. Control depends on hearing from the client this often.
const WAIT: Duration = Duration::from_secs(5);
/// A machine that gives no picture for this long can't be reached, whatever the reason.
const TOO_LONG: Duration = Duration::from_secs(15);
const MOST_INPUTS: usize = 200;
/// In letters, for all inputs of one request.
const LONGEST_TEXT: usize = 10_000;
const LONGEST_ADDRESS: usize = 2000;
const LARGEST_NUMBER: f64 = 100_000.0;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(watch)).routes(routes!(take, leave)).routes(routes!(send))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Known {
    /// The `number` that you have. Without it, the answer comes at once.
    after: Option<u64>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct Inputs {
    /// In the order in which they happened.
    inputs: Vec<ScreenInput>,
}

/// Who asks, and about which browser.
struct Viewer {
    place: Place,
    at: ScreenPlace,
}

impl FromRequestParts<Web> for Viewer {
    type Rejection = Failed;

    async fn from_request_parts(parts: &mut Parts, web: &Web) -> Result<Self, Failed> {
        let Id(workspace) = Id::<WorkspaceId>::from_request_parts(parts, web).await?;
        let Extension(live) = Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        let Extension(caller) = Extension::from_request_parts(parts, web).await.map_err(Error::internal)?;
        let place = Place::find(web, live, caller, workspace).await?;
        // Only clients of the user get here, and each has an ID.
        let sender = Extension::<Sender>::from_request_parts(parts, web).await;
        let Extension(Sender(client)) = sender.map_err(Error::internal)?;
        Ok(Self { place, at: ScreenPlace { workspace, client: id(&client)? } })
    }
}

/// See the browser of the agent in this workspace. Ask again with `after` as soon as you have shown the answer: the
/// next one comes when something is new, or after 5 seconds. Pictures are sent only to who keeps asking.
#[utoipa::path(get, path = "/v1/workspaces/{id}/browser", tag = "workbench",
    params(("id" = WorkspaceId, Path), Known), responses((status = 200, body = Screen)))]
async fn watch(
    State(web): State<Web>,
    Viewer { place, at }: Viewer,
    Query(Known { after }): Query<Known>,
) -> Result<Json<Screen>, Failed> {
    let wait_ms = u64::try_from(WAIT.as_millis()).unwrap_or(0);
    // Only when it is opened, because a client that was left open asks all the time.
    if after.is_none()
        && let Err(error) = place.wake(&web).await
    {
        return if error.code() == SANDBOX_WAKING {
            Ok(Json(unreachable(&error)))
        } else {
            Err(error.into())
        };
    }
    let content = WatchScreen { place: at, after, wait_ms };
    let asking = async {
        match place.ask(WATCH_SCREEN, &content, TOO_LONG).await {
            Err(error) if ["machine_not_connected", "machine_too_slow"].contains(&error.code()) => {
                // It knows already, so there is no hurry.
                if after == Some(0) {
                    sleep(WAIT).await;
                }
                Ok(unreachable(&error))
            }
            screen => screen,
        }
    };
    tokio::select! {
        screen = asking => Ok(Json(screen?)),
        () = web.stop.cancelled() => {
            Err(Error::conflict("hub_stopping", "The hub is stopping. Try again soon.").into())
        }
        () = until_removed(&web.store, at.client.to_string()) => {
            Err(Error::denied("client_removed", "This client was removed.").into())
        }
    }
}

fn unreachable(why: &Error) -> Screen {
    Screen {
        number: 0,
        state: ScreenState::Unreachable,
        reason: Some(why.message().into()),
        address: None,
        action: None,
        dialog: None,
        control: Control::Agent,
        picture: None,
    }
}

/// Take control of the browser, from the agent or from another client. The agent waits a while and then
/// hears why. It ends when you hand it back, or a minute after your last request about the browser.
#[utoipa::path(post, path = "/v1/workspaces/{id}/browser/control", tag = "workbench",
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn take(State(web): State<Web>, Viewer { place, at }: Viewer) -> Result<StatusCode, Failed> {
    place.wake(&web).await?;
    place.ask::<()>(TAKE_SCREEN, &at, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Hand the browser back to the agent, which hears that you used it. Does nothing if you don't have control.
#[utoipa::path(delete, path = "/v1/workspaces/{id}/browser/control", tag = "workbench",
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn leave(Viewer { place, at }: Viewer) -> Result<StatusCode, Failed> {
    place.ask::<()>(LEAVE_SCREEN, &at, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Use the browser while you have control. Send one request at a time, or they can arrive in another order.
#[utoipa::path(post, path = "/v1/workspaces/{id}/browser/input", tag = "workbench", request_body = Inputs,
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn send(
    State(web): State<Web>,
    Viewer { place, at }: Viewer,
    body: huxflux_web::Body<Inputs>,
) -> Result<StatusCode, Failed> {
    let huxflux_web::Body(Inputs { inputs }, _) = body;
    check(&inputs)?;
    let content = UseScreen { place: at, inputs };
    place.note_use(&web);
    place.ask::<()>(USE_SCREEN, &content, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn check(inputs: &[ScreenInput]) -> Result<()> {
    let is_near = |numbers: &[f64]| numbers.iter().all(|number| number.abs() <= LARGEST_NUMBER);
    let (mut letters, mut fits) = (0, inputs.len() <= MOST_INPUTS);
    fits &= inputs.len() == 1 || !inputs.iter().any(ScreenInput::is_step);
    for input in inputs {
        fits &= match input {
            ScreenInput::Move { x, y, .. } => is_near(&[*x, *y]),
            ScreenInput::Press(at) | ScreenInput::Release(at) => is_near(&[at.x, at.y]) && at.clicks <= 3,
            ScreenInput::Scroll { x, y, right, down } => is_near(&[*x, *y, *right, *down]),
            ScreenInput::Touch { fingers, .. } => {
                fingers.len() <= 10 && fingers.iter().all(|at| is_near(&[at.x, at.y]))
            }
            ScreenInput::KeyDown(key) | ScreenInput::KeyUp(key) => key.key.0.len() <= 32,
            ScreenInput::Text { text } => {
                letters += text.0.chars().count();
                true
            }
            ScreenInput::Open { address } => {
                let is_page = ["http://", "https://"].iter().any(|start| address.0.starts_with(start));
                is_page && address.0.len() <= LONGEST_ADDRESS
            }
            ScreenInput::Accept { text } => {
                letters += text.as_ref().map_or(0, |text| text.0.chars().count());
                true
            }
            ScreenInput::Back | ScreenInput::Dismiss => true,
        };
    }
    if fits && letters <= LONGEST_TEXT {
        return Ok(());
    }
    Err(Error::invalid(
        "invalid_input",
        "This is too much for one request, no position on a screen, or no address of a page.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_too_much_is_refused_without_repeating_it() {
        let read = |text: &str| serde_json::from_str::<Vec<ScreenInput>>(text).unwrap();
        check(&read(r#"[{ "type": "text", "text": "hunter2" }, { "type": "move", "x": 0, "y": 1 }]"#))
            .unwrap();
        let long = "x".repeat(LONGEST_TEXT / 2 + 1);
        for wrong in [
            format!(r#"[{{ "type": "text", "text": "{long}" }}, {{ "type": "text", "text": "{long}" }}]"#),
            r#"[{ "type": "scroll", "x": 0, "y": 1, "right": 0, "down": 1e300 }]"#.into(),
            format!(r#"[{{ "type": "key_down", "key": "{long}" }}]"#),
            r#"[{ "type": "open", "address": "file:///etc/passwd" }]"#.into(),
            r#"[{ "type": "back" }, { "type": "back" }]"#.into(),
            format!("[{}]", [r#"{ "type": "move", "x": 0, "y": 1 }"#; MOST_INPUTS + 1].join(",")),
        ] {
            let error = check(&read(&wrong)).unwrap_err();
            assert_eq!(error.code(), "invalid_input");
            assert!(!error.message().contains("xx"));
        }
    }
}
