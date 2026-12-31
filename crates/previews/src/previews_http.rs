use axum::{Extension, Json, extract::State, http::StatusCode};
use huxflux_kernel::{PreviewId, Result};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_store::NewEvent;
use huxflux_web::{Body, Failed, Id, Sender, Web};
use huxflux_workbench::Place;
use serde_json::json;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    previews_model::{NewPreview, OpenedPreview, Preview, PreviewLink},
    previews_service::{check, closed},
    previews_state::{Previews, missing},
};

/// These need an `Extension` with the hub's `Previews`, and one with its `Live`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list, open)).routes(routes!(link)).routes(routes!(close))
}

/// List the previews that are open. `preview.opened` and `preview.closed` say when that changes.
#[utoipa::path(get, path = "/v1/previews", tag = "previews", responses((status = 200, body = Vec<Preview>)))]
async fn list(
    Extension(previews): Extension<Previews>,
    Extension(caller): Extension<Caller>,
) -> Result<Json<Vec<Preview>>, Failed> {
    caller.require_user()?;
    Ok(Json(previews.list()))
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
    let event = NewEvent {
        topic: format!("preview:{}", opened.preview.id),
        kind: "preview.opened",
        actor: Some("user".into()),
        data: json!(opened.preview),
    };
    web.store.write(move |tx| tx.publish(event)).await?;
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
    web.store.write(move |tx| tx.publish(closed(id, Some("user")))).await?;
    Ok(StatusCode::NO_CONTENT)
}
