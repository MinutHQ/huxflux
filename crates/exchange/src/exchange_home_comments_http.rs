use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch},
};
use huxflux_artifacts::{change_comment, comment_from_elsewhere, delete_comment, shared_comments};
use huxflux_commonartifacts::{CommentChange, CommentInfo, NewComment, Page};
use huxflux_web::Web;

use crate::{
    exchange_home_http::{Sent, artifact_id, key_of},
    exchange_home_visitor::Asking,
    exchange_refused::Answer,
};

pub(crate) fn routes() -> Router<Web> {
    Router::new()
        .route("/artifacts/{id}/comments", get(comments).post(comment))
        .route("/artifacts/{id}/comments/{comment}", patch(edit_comment).delete(remove_comment))
}

async fn comments(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
) -> Answer<Json<Page<CommentInfo>>> {
    let id = artifact_id(&id)?;
    let items = web.store.read(move |connection| shared_comments(connection, &asking.visitor, id)).await?;
    Ok(Json(Page { items, next: None, after: None }))
}

async fn comment(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Sent(new): Sent<NewComment>,
) -> Answer<(StatusCode, Json<CommentInfo>)> {
    let (id, key) = (artifact_id(&id)?, key_of(&headers)?);
    let work = web.store.write(move |tx| comment_from_elsewhere(tx, &asking.visitor, id, new, &key));
    let (comment, is_new) = work.await?;
    Ok((if is_new { StatusCode::CREATED } else { StatusCode::OK }, Json(comment)))
}

async fn edit_comment(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, comment)): Path<(String, String)>,
    Sent(new): Sent<CommentChange>,
) -> Answer<Json<CommentInfo>> {
    let id = artifact_id(&id)?;
    let work = web.store.write(move |tx| change_comment(tx, &asking.visitor, id, &comment, new));
    Ok(Json(work.await?))
}

async fn remove_comment(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, comment)): Path<(String, String)>,
) -> Answer<StatusCode> {
    let id = artifact_id(&id)?;
    web.store.write(move |tx| delete_comment(tx, &asking.visitor, id, &comment)).await?;
    Ok(StatusCode::NO_CONTENT)
}
