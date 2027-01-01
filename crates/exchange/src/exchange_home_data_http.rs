//! What pages save, at the home of their artifact.

use std::time::Duration;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, put},
};
use huxflux_artifacts::{RecordChange, add_record, change_record, records, remove_record};
use huxflux_commonartifacts::{NewRecord, Page, Record, RecordChanges};
use huxflux_web::Web;
use serde::Deserialize;

use crate::{
    exchange_home_http::{Sent, artifact_id, key_of},
    exchange_home_visitor::Asking,
    exchange_news::{Since, news},
    exchange_refused::{Answer, Refused},
};

pub(crate) fn routes() -> Router<Web> {
    Router::new()
        .route("/artifacts/{id}/data/{collection}", get(list).post(add))
        .route("/artifacts/{id}/data/{collection}/changes", get(changes))
        .route("/artifacts/{id}/data/{collection}/{record}", put(change).delete(remove))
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
    Extension(asking): Extension<Asking>,
    Path((id, collection)): Path<(String, String)>,
    Query(Following { after, wait }): Query<Following>,
) -> Answer<Json<RecordChanges>> {
    let (id, wait) = (artifact_id(&id)?, Duration::from_secs(wait.into()));
    Ok(Json(news(&web, &asking.visitor, id, &collection, Since { after, wait }).await?))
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

/// `"2"`, and also `2` or `W/"2"`, which some clients and proxies make of it.
fn rev_of(headers: &HeaderMap) -> Answer<u64> {
    let rev = headers.get(header::IF_MATCH).and_then(|rev| rev.to_str().ok());
    let rev = rev.and_then(|rev| rev.trim_start_matches("W/").trim_matches('"').parse().ok());
    rev.ok_or_else(|| Refused::invalid("Send the `rev` that you have as If-Match."))
}

async fn change(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, collection, record)): Path<(String, String, String)>,
    headers: HeaderMap,
    Sent(NewRecord { value }): Sent<NewRecord>,
) -> Answer<Json<Record>> {
    let id = artifact_id(&id)?;
    let change = RecordChange { record, rev: rev_of(&headers)?, value };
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
