use axum::{
    Extension, Json,
    extract::{Request, State},
    http::{StatusCode, Version},
};
use huxflux_kernel::{Error, PreviewId, Result};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_store::NewEvent;
use huxflux_web::{Binary, Body, Failed, Id, Sender, Snapshot, Web};
use huxflux_workbench::Place;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    previews_carried::carry,
    previews_events::PreviewEvent,
    previews_model::{NewPreview, OpenedPreview, Preview, PreviewLink},
    previews_service::{check, close_all, closed},
    previews_state::{Previews, missing},
};

/// These need an `Extension` with the hub's `Previews`, and one with its `Live`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, open))
        .routes(routes!(link))
        .routes(routes!(close))
        .routes(routes!(connect))
        .merge(crate::previews_localhost_http::routes())
}

/// List the previews that are open. `preview.opened` and `preview.closed` say when that changes.
#[utoipa::path(get, path = "/v1/previews", tag = "previews", responses((status = 200, body = Snapshot<Vec<Preview>>)))]
async fn list(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
) -> Result<Json<Snapshot<Vec<Preview>>>, Failed> {
    caller.require_user()?;
    web.look(async { Ok(previews.list()) }).await
}

/// Open a port of a running process for a browser. It gets an address of its own, and the link lets one browser in.
///
/// Stays open while the server restarts. Opening the same port again gives another link to the same preview.
#[utoipa::path(post, path = "/v1/previews", tag = "previews", request_body = NewPreview,
    responses((status = 200, body = OpenedPreview)))]
async fn open(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(client)): Extension<Sender>,
    Body(wanted, _): Body<NewPreview>,
) -> Result<Json<OpenedPreview>, Failed> {
    let place = Place::find(&web, live, caller, wanted.workspace).await?;
    place.wake(&web).await?;
    let opened = previews.open(&web, &client, place.machine, wanted).await?;
    let event = NewEvent::new(
        format!("preview:{}", opened.preview.id),
        Some("user".into()),
        &PreviewEvent::Opened(opened.preview.clone()),
    )?;
    web.store.write(move |tx| tx.publish(event)).await?;
    close_all(&web.store, &previews, previews.replaced_by(opened.preview.id)).await;
    // The workspace or the app could have been removed in between.
    check(&web.store, &previews).await;
    Ok(Json(opened))
}

/// Get another link to a preview, for one more browser.
#[utoipa::path(post, path = "/v1/previews/{id}/links", tag = "previews", params(("id" = PreviewId, Path)),
    responses((status = 200, body = PreviewLink)))]
async fn link(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(client)): Extension<Sender>,
    Id(id): Id<PreviewId>,
) -> Result<Json<PreviewLink>, Failed> {
    caller.require_user()?;
    let link = previews.link(&web, &client, id)?;
    check(&web.store, &previews).await;
    Ok(Json(link))
}

/// Carry one connection of a browser to a preview on the caller's own device. The content is what the browser sends, and
/// the answer is what it gets. Both go on at once, so this needs HTTP/2.
#[utoipa::path(post, path = "/v1/previews/{id}/connections", tag = "previews", params(("id" = PreviewId, Path)),
    request_body(content = Binary, content_type = "application/octet-stream"),
    responses((status = 200, body = Binary, content_type = "application/octet-stream")))]
async fn connect(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(client)): Extension<Sender>,
    Id(id): Id<PreviewId>,
    request: Request,
) -> Result<axum::body::Body, Failed> {
    caller.require_user()?;
    let open = previews.of_device(&client, id)?;
    if request.version() != Version::HTTP_2 {
        let text = "Send this over HTTP/2, which works in the encrypted connection of an app.";
        return Err(Error::invalid("needs_http2", text).into());
    }
    Ok(carry(&web, open, request.into_body())?)
}

/// Close a preview for everybody. The server goes on.
#[utoipa::path(delete, path = "/v1/previews/{id}", tag = "previews", params(("id" = PreviewId, Path)),
    responses((status = 204)))]
async fn close(
    State(web): State<Web>,
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<PreviewId>,
) -> Result<StatusCode, Failed> {
    caller.require_user()?;
    if !previews.close(id) {
        return Err(missing().into());
    }
    web.store.write(move |tx| tx.publish(closed(id, Some("user"))?)).await?;
    Ok(StatusCode::NO_CONTENT)
}
