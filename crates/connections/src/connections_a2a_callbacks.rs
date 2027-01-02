use std::collections::BTreeMap;

use axum::{
    body::Bytes,
    extract::{Path, Query, State as Shared},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, Result};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands::{add_callback::add_callback, remove_callback::remove_callback},
    connections_a2a_http::{Answer, admit, find_id, said},
    connections_callbacks_model::{Callback, NewCallback, Proof},
    connections_callbacks_store::of_request,
    connections_follow::Desk,
    connections_queries::find,
};

#[derive(Deserialize)]
struct Wanted {
    #[serde(default)]
    id: Option<String>,
    url: String,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    authentication: Option<Authentication>,
}

#[derive(Deserialize)]
struct Authentication {
    scheme: String,
    #[serde(default)]
    credentials: Option<String>,
}

pub(crate) fn wanted(body: Value) -> Result<NewCallback> {
    let wrong = |error| Error::invalid("invalid_arguments", format!("The configuration is wrong: {error}"));
    let Wanted { id, url, token, authentication } = serde_json::from_value(body).map_err(wrong)?;
    let given = |text: Option<String>| text.filter(|text| !text.is_empty());
    let (scheme, credentials) = authentication.map(|how| (how.scheme, given(how.credentials))).unzip();
    let proof = Proof { token: given(token), scheme, credentials: credentials.flatten() };
    Ok(NewCallback { id, url, proof })
}

/// Without the secrets, which only the receiver needs.
fn shown(one: &Callback) -> Value {
    let mut shown = json!({ "id": one.id, "taskId": one.request, "url": one.url });
    if let (Some(shown), Some(scheme)) = (shown.as_object_mut(), &one.proof.scheme) {
        shown.insert("authentication".into(), json!({ "scheme": scheme }));
    }
    shown
}

fn own(connection: &Connection, me: ConnectionId, request: OutsideRequestId) -> Result<Vec<Callback>> {
    find(connection, me, request)?;
    of_request(connection, request)
}

type Asked = Query<BTreeMap<String, String>>;

pub(crate) async fn add(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path(id): Path<String>,
    body: Bytes,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let (id, body) = (find_id(&id)?, serde_json::from_slice(&body));
    let new = wanted(body.map_err(|_| Error::invalid("invalid_arguments", "This is not JSON."))?)?;
    let added = desk.web.store.write(move |tx| add_callback(tx, me, id, &new)).await?;
    Ok(said(&shown(&added)))
}

pub(crate) async fn list(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path(id): Path<String>,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let id = find_id(&id)?;
    let all = desk.read(me, move |connection| own(connection, me, id)).await?;
    let all: Vec<_> = all.iter().map(shown).collect();
    Ok(said(&json!({ "configs": all, "nextPageToken": "" })))
}

pub(crate) async fn read(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path((id, callback)): Path<(String, String)>,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let id = find_id(&id)?;
    let all = desk.read(me, move |connection| own(connection, me, id)).await?;
    let found = all.iter().find(|one| one.id == callback);
    let missing = || Error::not_found("callback_not_found", "This task has no such configuration.");
    Ok(said(&shown(found.ok_or_else(missing)?)))
}

pub(crate) async fn remove(
    Shared(desk): Shared<Desk>,
    headers: HeaderMap,
    Query(query): Asked,
    Path((id, callback)): Path<(String, String)>,
) -> Answer {
    let me = admit(&desk, &headers, &query).await?.id;
    let id = find_id(&id)?;
    desk.web.store.write(move |tx| remove_callback(tx, me, id, &callback)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
