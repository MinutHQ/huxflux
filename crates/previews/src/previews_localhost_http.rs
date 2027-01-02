use std::{convert::Infallible, fmt::Display, str::FromStr};

use axum::{
    Extension, Json,
    extract::{Path, Request, State, WebSocketUpgrade},
    http::{StatusCode, Version},
    response::{IntoResponse, Response, Sse, sse::Event as Frame},
};
use futures_util::Stream;
use huxflux_kernel::{Error, LocalhostId, Result};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_store::NewEvent;
use huxflux_web::{Binary, Body, Failed, Id, Sender, Snapshot, Web};
use huxflux_workbench::Place;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    previews_events::PreviewEvent,
    previews_localhost::{missing, new_localhost},
    previews_localhost_follow::follow,
    previews_localhost_model::{Localhost, LocalhostNews, NewLocalhost, OffReason},
    previews_localhost_pass::{LARGEST, pass, pass_socket},
    previews_service::check,
    previews_state::Previews,
};

/// Only the app that turned this on can connect.
type Who = (Extension<Caller>, Extension<Sender>);

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, turn_on))
        .routes(routes!(turn_off))
        .routes(routes!(connect, connect_socket))
}

/// List the devices that have the ports of a workspace at their own `localhost`. `localhost.opened` and
/// `localhost.closed` say when that changes.
#[utoipa::path(get, path = "/v1/localhost", tag = "previews",
    responses((status = 200, body = Snapshot<Vec<Localhost>>)))]
async fn list(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
) -> Result<Json<Snapshot<Vec<Localhost>>>, Failed> {
    caller.require_user()?;
    web.look(async { Ok(previews.localhosts().list()) }).await
}

/// Use the ports of a workspace as `localhost` on the caller's own device, while it reads the events of the answer:
/// `on`, then `ports` at the start and after each change, and `off` at the end. Without `off`, ask again.
#[utoipa::path(post, path = "/v1/localhost", tag = "previews", request_body = NewLocalhost,
    responses((status = 200, body = LocalhostNews, content_type = "text/event-stream")))]
async fn turn_on(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(client)): Extension<Sender>,
    Body(NewLocalhost { workspace }, _): Body<NewLocalhost>,
) -> Result<Sse<impl Stream<Item = Result<Frame, Infallible>>>, Failed> {
    let machine = Place::find(&web, live, caller, workspace).await?.machine;
    // Without it, an app on the same computer only finds its own ports taken.
    let shown = previews.servers().show_place(machine).await.ok();
    let now_ms = web.store.clock.now().as_millisecond();
    let localhost = new_localhost(workspace, machine, client, now_ms);
    let shared = previews.localhosts().add(localhost.clone(), web.stop.child_token())?;
    let news = follow(web.clone(), previews.clone(), shared, shown);
    let topic = format!("localhost:{}", localhost.id);
    let event = NewEvent::new(topic, Some("user".into()), &PreviewEvent::LocalhostOpened(localhost))?;
    web.store.write(move |tx| tx.publish(event)).await?;
    // The workspace or the app could have been removed in between.
    check(&web.store, &previews).await;
    Ok(news)
}

/// Stop using a workspace as `localhost`, on whichever device that is. The servers go on.
#[utoipa::path(delete, path = "/v1/localhost/{id}", tag = "previews", params(("id" = LocalhostId, Path)),
    responses((status = 204)))]
async fn turn_off(
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<LocalhostId>,
) -> Result<StatusCode, Failed> {
    caller.require_user()?;
    if previews.localhosts().close(id, Some(OffReason::Closed)) {
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(missing().into())
}

/// Carry one connection to a port of the workspace, for the app that turned this on. The content is what the device
/// sends, and the answer what it gets. Both go on at once, so this needs HTTP/2.
#[utoipa::path(post, path = "/v1/localhost/{id}/ports/{port}/connections", tag = "previews",
    params(("id" = LocalhostId, Path), ("port" = u16, Path)),
    request_body(content = Binary, content_type = "application/octet-stream"),
    responses((status = 200, body = Binary, content_type = "application/octet-stream")))]
async fn connect(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(live): Extension<Live>,
    (Extension(caller), Extension(Sender(client))): Who,
    Path(path): Path<(String, String)>,
    request: Request,
) -> Result<axum::body::Body, Failed> {
    caller.require_user()?;
    let (id, port) = place(&path)?;
    let shared = previews.localhosts().of(&client, id)?;
    if request.version() != Version::HTTP_2 {
        let text = "Send this over HTTP/2, or open a WebSocket at the same address.";
        return Err(Error::invalid("needs_http2", text).into());
    }
    let room = shared.place()?;
    live.note_use(shared.localhost.machine, web.store.clock.now().as_millisecond());
    let server = shared.connect(previews.servers(), port).await?;
    Ok(pass(&web, &shared, room, server, request.into_body()))
}

/// The same as a `WebSocket`, without HTTP/2. Binary messages of up to 256 KB carry the bytes. An empty one says that
/// its side has sent everything. If the hub's never comes, the connection broke off.
#[utoipa::path(get, path = "/v1/localhost/{id}/ports/{port}/connections", tag = "previews",
    params(("id" = LocalhostId, Path), ("port" = u16, Path)), responses((status = 101)))]
async fn connect_socket(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(live): Extension<Live>,
    (Extension(caller), Extension(Sender(client))): Who,
    Path(path): Path<(String, String)>,
    socket: WebSocketUpgrade,
) -> Result<Response, Failed> {
    caller.require_user()?;
    let (id, port) = place(&path)?;
    let shared = previews.localhosts().of(&client, id)?;
    let room = shared.place()?;
    live.note_use(shared.localhost.machine, web.store.clock.now().as_millisecond());
    let server = shared.connect(previews.servers(), port).await?;
    let socket = socket.max_message_size(LARGEST).max_frame_size(LARGEST);
    Ok(socket.on_upgrade(move |socket| pass_socket(shared, room, server, socket)).into_response())
}

fn place((id, port): &(String, String)) -> Result<(LocalhostId, u16)> {
    Ok((parsed(id)?, parsed(port)?))
}

fn parsed<T: FromStr<Err: Display>>(text: &str) -> Result<T> {
    text.parse().map_err(|error: T::Err| Error::invalid("invalid_id", error.to_string()))
}
