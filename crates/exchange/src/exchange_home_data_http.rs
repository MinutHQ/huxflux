//! Comments, and what pages save.

use std::time::Duration;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, patch, put},
};
use huxflux_access::until_removed;
use huxflux_artifacts::{
    RecordChange, Visitor, add_record, change_comment, change_record, comment_from_elsewhere, delete_comment,
    record_changes, records, remove_record, shared_comments,
};
use huxflux_commonartifacts::{
    CommentChange, CommentInfo, NewComment, NewRecord, Page, Record, RecordChanges,
};
use huxflux_kernel::ArtifactId;
use huxflux_web::Web;
use serde::Deserialize;
use tokio::{
    sync::broadcast::error::RecvError,
    time::{Instant, sleep_until},
};

use crate::{
    exchange_home_http::{Sent, artifact_id, key_of},
    exchange_home_visitor::Asking,
    exchange_refused::{Answer, Refused},
};

/// Before anything between both sides ends a connection that says nothing.
const LONGEST_WAIT: Duration = Duration::from_secs(50);

pub(crate) fn routes() -> Router<Web> {
    Router::new()
        .route("/artifacts/{id}/comments", get(comments).post(comment))
        .route("/artifacts/{id}/comments/{comment}", patch(edit_comment).delete(remove_comment))
        .route("/artifacts/{id}/data/{collection}", get(list).post(add))
        .route("/artifacts/{id}/data/{collection}/changes", get(changes))
        .route("/artifacts/{id}/data/{collection}/{record}", put(change).delete(remove))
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

#[derive(Debug, Deserialize)]
struct Listing {
    cursor: Option<String>,
}

async fn list(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, collection)): Path<(String, String)>,
    Query(Listing { cursor }): Query<Listing>,
) -> Answer<Json<Page<Record>>> {
    let id = artifact_id(&id)?;
    let read = web
        .store
        .read(move |connection| records(connection, &asking.visitor, id, &collection, cursor.as_deref()));
    Ok(Json(read.await?))
}

#[derive(Debug, Deserialize)]
struct Following {
    after: String,
    /// In seconds.
    #[serde(default)]
    wait: u32,
}

async fn changes(
    State(web): State<Web>,
    Extension(Asking { visitor, client }): Extension<Asking>,
    Path((id, collection)): Path<(String, String)>,
    Query(Following { after, wait }): Query<Following>,
) -> Answer<Json<RecordChanges>> {
    let id = artifact_id(&id)?;
    let until = Instant::now() + Duration::from_secs(wait.into()).min(LONGEST_WAIT);
    let stop = web.stop.clone();
    let removed = until_removed(&web.store, client);
    tokio::select! {
        found = news(&web, visitor, id, collection, after, until) => found,
        () = stop.cancelled() => Err(Refused::invalid("The hub stops.")),
        () = removed => Err(huxflux_kernel::Error::new(
            huxflux_kernel::ErrorKind::Unauthenticated, "unknown_client", "This token was taken back.",
        ).into()),
    }
}

/// Answers as soon as there is something that this one may see.
async fn news(
    web: &Web,
    visitor: Visitor,
    id: ArtifactId,
    collection: String,
    mut after: String,
    until: Instant,
) -> Answer<Json<RecordChanges>> {
    // Before reading, so that nothing falls in between.
    let mut events = web.store.subscribe();
    let topic = format!("artifact:{id}");
    loop {
        let (visitor, collection, asked) = (visitor.clone(), collection.clone(), after);
        let read =
            web.store.read(move |connection| record_changes(connection, &visitor, id, &collection, &asked));
        let found = read.await?;
        if !found.changed.is_empty() || !found.removed.is_empty() || Instant::now() >= until {
            return Ok(Json(found));
        }
        after = found.after.clone();
        loop {
            tokio::select! {
                () = sleep_until(until) => return Ok(Json(found)),
                event = events.recv() => match event {
                    Ok(event) if event.topic == topic => break,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => break,
                    Err(RecvError::Closed) => return Ok(Json(found)),
                },
            }
        }
    }
}

async fn add(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, collection)): Path<(String, String)>,
    headers: HeaderMap,
    Sent(NewRecord { value }): Sent<NewRecord>,
) -> Answer<(StatusCode, Json<Record>)> {
    let (id, key) = (artifact_id(&id)?, key_of(&headers)?);
    let work = web.store.write(move |tx| add_record(tx, &asking.visitor, id, &collection, value, &key));
    let (record, is_new) = work.await?;
    Ok((if is_new { StatusCode::CREATED } else { StatusCode::OK }, Json(record)))
}

async fn change(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, collection, record)): Path<(String, String, String)>,
    headers: HeaderMap,
    Sent(NewRecord { value }): Sent<NewRecord>,
) -> Answer<Json<Record>> {
    let id = artifact_id(&id)?;
    let rev = headers.get(header::IF_MATCH).and_then(|rev| rev.to_str().ok()?.trim_matches('"').parse().ok());
    let rev = rev.ok_or_else(|| Refused::invalid("Send the `rev` that you have as If-Match."))?;
    let change = RecordChange { record, rev, value };
    let work = web.store.write(move |tx| change_record(tx, &asking.visitor, id, &collection, change));
    Ok(Json(work.await?))
}

async fn remove(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, collection, record)): Path<(String, String, String)>,
) -> Answer<StatusCode> {
    let id = artifact_id(&id)?;
    web.store.write(move |tx| remove_record(tx, &asking.visitor, id, &collection, &record)).await?;
    Ok(StatusCode::NO_CONTENT)
}
