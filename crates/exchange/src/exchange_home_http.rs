//! The hub as the home of artifacts, for other systems that the user has connected to it.

use axum::{
    Extension, Json, Router,
    extract::{FromRequest, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{from_fn_with_state, map_response},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use huxflux_artifacts::{
    Incoming, Published, Target, Visitor, check_shared_file, delete_version, history, limits, missing_files,
    receive_version, remove_shared, shared, shared_artifact, shared_version, user_name,
};
use huxflux_commonartifacts::{
    ArtifactInfo, Code, Description, Me, Missing, NewArtifact, NewVersion, Obstacle, Page, Refusal, Space,
    VERSION, VersionInfo, WELL_KNOWN, sha256,
};
use huxflux_files::{Files, Who, receive_file};
use huxflux_kernel::{ArtifactId, Error, FileHash, Result};
use huxflux_store::Tx;
use huxflux_web::Web;
use rusqlite::Connection;
use serde::{Deserialize, de::DeserializeOwned};

use crate::{
    exchange_home_comments_http, exchange_home_data_http,
    exchange_home_visitor::{Asking, sign_in},
    exchange_refused::{Answer, Refused, in_form},
    exchange_spaces::{project_for, project_of, spaces},
};

/// All that the key of another system opens.
pub const API: &str = "/common-artifacts/v1";
const LONGEST_KEY: usize = 200;

/// Each request brings its own token. They need an `Extension` with `Files`.
pub fn home_routes(web: &Web) -> Router<Web> {
    let api = Router::new()
        .route("/me", get(me))
        .route("/spaces", get(list_spaces))
        .route("/spaces/{space}/missing", post(missing))
        .route("/spaces/{space}/files/{hash}", put(send_file))
        .route("/artifacts", get(list).post(create))
        .route("/artifacts/{id}", get(info).delete(remove))
        .route("/artifacts/{id}/versions", get(versions).post(add_version))
        .route("/artifacts/{id}/versions/{version}", get(version).delete(remove_version))
        .route("/artifacts/{id}/missing", post(missing_for))
        .route("/artifacts/{id}/files/{hash}", get(file).put(send_file_for))
        .merge(exchange_home_comments_http::routes())
        .merge(exchange_home_data_http::routes())
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .layer(from_fn_with_state(web.clone(), sign_in))
        .layer(map_response(in_form));
    Router::new().route(WELL_KNOWN, get(describe)).nest(API, api)
}

async fn nothing() -> Refused {
    Refused(Box::new(Refusal::new(Code::NotFound, "There is nothing at this address.")))
}

/// JSON, with errors in the form of the protocol.
pub(crate) struct Sent<T>(pub(crate) T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Sent<T> {
    type Rejection = Refused;

    async fn from_request(request: Request, state: &S) -> Result<Self, Refused> {
        Ok(Self(Json::<T>::from_request(request, state).await?.0))
    }
}

/// So that something with another form looks like something that doesn't exist.
pub(crate) fn artifact_id(text: &str) -> Answer<ArtifactId> {
    text.parse().map_err(|_| Refused(Box::new(Refusal::new(Code::NotFound, "There is no such artifact."))))
}

fn file_hash(text: &str) -> Answer<FileHash> {
    text.parse().map_err(|_| Refused::invalid("A file has its SHA-256 as its name."))
}

pub(crate) fn key_of(headers: &HeaderMap) -> Answer<String> {
    let key = headers.get("idempotency-key").and_then(|key| key.to_str().ok()).unwrap_or_default();
    if key.is_empty() || key.len() > LONGEST_KEY {
        let text = format!("Send an Idempotency-Key with 1 to {LONGEST_KEY} characters.");
        return Err(Refused::invalid(text));
    }
    Ok(key.into())
}

async fn describe(State(web): State<Web>) -> Answer<Json<Description>> {
    let limits = web.store.read(limits).await?;
    Ok(Json(Description {
        versions: vec![VERSION],
        name: "Huxflux".into(),
        // The hub doesn't know under which address others reach it.
        api: API.into(),
        features: [Description::PUSH, Description::COMMENTS, Description::DATA].map(Into::into).into(),
        auth: vec!["token".into()],
        limits,
    }))
}

async fn me(State(web): State<Web>) -> Answer<Json<Me>> {
    let name = web.store.read(user_name).await?;
    Ok(Json(Me { id: "user".into(), name, avatar: None }))
}

async fn list_spaces(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
) -> Answer<Json<Page<Space>>> {
    let items = web.store.read(move |connection| spaces(connection, &asking.visitor)).await?;
    Ok(Json(Page { items, next: None, after: None }))
}

async fn missing(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(space): Path<String>,
    Sent(asked): Sent<Missing>,
) -> Answer<Json<Missing>> {
    which_missing(&web, asking.visitor, asked, move |connection, visitor| {
        project_for(connection, visitor, &space).map(drop)
    })
    .await
}

/// For someone who may edit this artifact, without seeing its space.
async fn missing_for(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
    Sent(asked): Sent<Missing>,
) -> Answer<Json<Missing>> {
    let id = artifact_id(&id)?;
    which_missing(&web, asking.visitor, asked, move |connection, visitor| visitor.check_write(connection, id))
        .await
}

async fn which_missing(
    web: &Web,
    visitor: Visitor,
    asked: Missing,
    may: impl FnOnce(&Connection, &Visitor) -> Result<()> + Send + 'static,
) -> Answer<Json<Missing>> {
    let hashes = asked.sha256.iter().map(|hash| file_hash(hash)).collect::<Answer<Vec<_>>>()?;
    let read = web.store.write(move |tx| {
        may(tx.connection(), &visitor)?;
        if hashes.len() as u64 > u64::from(limits(tx.connection())?.files) {
            return Err(Error::invalid("too_large", "Ask about fewer files at once."));
        }
        let missing = missing_files(tx, &visitor, &hashes)?;
        Ok(missing.iter().map(ToString::to_string).collect())
    });
    Ok(Json(Missing { sha256: read.await?, ..Missing::default() }))
}

async fn send_file(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    Extension(asking): Extension<Asking>,
    Path((space, hash)): Path<(String, String)>,
    request: Request,
) -> Answer<StatusCode> {
    let hash = file_hash(&hash)?;
    let who = asking.visitor.who();
    web.store.read(move |connection| project_for(connection, &asking.visitor, &space)).await?;
    save_file(&web, &files, hash, who, request).await
}

async fn send_file_for(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    Extension(asking): Extension<Asking>,
    Path((id, hash)): Path<(String, String)>,
    request: Request,
) -> Answer<StatusCode> {
    let (id, hash, who) = (artifact_id(&id)?, file_hash(&hash)?, asking.visitor.who());
    web.store.read(move |connection| asking.visitor.check_write(connection, id)).await?;
    save_file(&web, &files, hash, who, request).await
}

async fn save_file(
    web: &Web,
    files: &Files,
    hash: FileHash,
    who: Who,
    request: Request,
) -> Answer<StatusCode> {
    let limits = web.store.read(limits).await?;
    let size =
        request.headers().get(header::CONTENT_LENGTH).and_then(|size| size.to_str().ok()?.parse().ok());
    let size: u64 = size.ok_or_else(|| Refused::invalid("Say how long it is with Content-Length."))?;
    if size > limits.file_bytes {
        return Err(Obstacle::TooLarge.into());
    }
    receive_file(&web.store, files, who, hash, size, request.into_body()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct Listing {
    space: Option<String>,
    cursor: Option<String>,
}

async fn list(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Query(Listing { space, cursor }): Query<Listing>,
) -> Answer<Json<Page<ArtifactInfo>>> {
    let read = web.store.read(move |connection| {
        if let Some(space) = &space {
            project_of(connection, &asking.visitor, space)?;
        }
        shared(connection, &asking.visitor, space.as_deref(), cursor.as_deref())
    });
    Ok(Json(read.await?))
}

async fn info(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Answer<Response> {
    let id = artifact_id(&id)?;
    let info = web.store.read(move |connection| shared_artifact(connection, &asking.visitor, id)).await?;
    // Everything counts, so a change of access does too.
    let mark = format!("\"{}\"", sha256(&serde_json::to_vec(&info).map_err(Error::internal)?));
    let known = headers.get(header::IF_NONE_MATCH).and_then(|known| known.to_str().ok()).unwrap_or_default();
    let mut response = if known.split(',').any(|known| known.trim().trim_start_matches("W/") == mark) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Json(info).into_response()
    };
    let mark = HeaderValue::from_str(&mark).map_err(Error::internal)?;
    response.headers_mut().insert(header::ETAG, mark);
    Ok(response)
}

type Saved = (StatusCode, Json<ArtifactInfo>);

/// Everything is checked in the same transaction that saves, so nothing can change in between.
fn save(tx: &mut Tx<'_>, visitor: &Visitor, new: &Incoming) -> Result<Answer<Saved>> {
    match receive_version(tx, visitor, new) {
        Ok(Ok(Published { id, is_new, .. })) => {
            let status = if is_new { StatusCode::CREATED } else { StatusCode::OK };
            Ok(Ok((status, Json(shared_artifact(tx.connection(), visitor, id)?))))
        }
        Ok(Err(obstacle)) => Ok(Err(Refused::from(obstacle))),
        Err(error) if error.code() == "artifact_changed" => {
            let Refused(mut refusal) = error.into();
            if let Target::Next { artifact, .. } = new.target {
                let now = shared_artifact(tx.connection(), visitor, artifact)?;
                refusal.current = Some(now.current);
                refusal.updated_by = now.updated_by.map(Box::new);
            }
            Ok(Err(Refused(refusal)))
        }
        Err(error) => Err(error),
    }
}

async fn create(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    headers: HeaderMap,
    Sent(NewArtifact { space, manifest }): Sent<NewArtifact>,
) -> Answer<Saved> {
    let key = key_of(&headers)?;
    let work = web.store.write(move |tx| {
        let project = project_for(tx.connection(), &asking.visitor, &space)?;
        save(tx, &asking.visitor, &Incoming { target: Target::New { project, key }, manifest })
    });
    work.await?
}

async fn add_version(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
    Sent(NewVersion { based_on, manifest }): Sent<NewVersion>,
) -> Answer<Saved> {
    let target = Target::Next { artifact: artifact_id(&id)?, based_on };
    web.store.write(move |tx| save(tx, &asking.visitor, &Incoming { target, manifest })).await?
}

async fn remove(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
) -> Answer<StatusCode> {
    let id = artifact_id(&id)?;
    web.store.write(move |tx| remove_shared(tx, &asking.visitor, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn versions(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path(id): Path<String>,
) -> Answer<Json<Page<VersionInfo>>> {
    let id = artifact_id(&id)?;
    let items = web.store.read(move |connection| history(connection, &asking.visitor, id)).await?;
    Ok(Json(Page { items, next: None, after: None }))
}

async fn version(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, version)): Path<(String, String)>,
) -> Answer<Response> {
    let id = artifact_id(&id)?;
    let read = web.store.read(move |connection| shared_version(connection, &asking.visitor, id, &version));
    let mut response = read.await?.into_response();
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    harmless(&mut response);
    Ok(response)
}

async fn remove_version(
    State(web): State<Web>,
    Extension(asking): Extension<Asking>,
    Path((id, version)): Path<(String, String)>,
) -> Answer<StatusCode> {
    let id = artifact_id(&id)?;
    web.store.write(move |tx| delete_version(tx, &asking.visitor, id, &version)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn file(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    Extension(asking): Extension<Asking>,
    Path((id, hash)): Path<(String, String)>,
    request: Request,
) -> Answer<Response> {
    let id = artifact_id(&id)?;
    let hash = file_hash(&hash)?;
    web.store.read(move |connection| check_shared_file(connection, &asking.visitor, id, hash)).await?;
    let mut response = files.content(hash, request).await?;
    let plain = HeaderValue::from_static("application/octet-stream");
    response.headers_mut().insert(header::CONTENT_TYPE, plain);
    harmless(&mut response);
    Ok(response)
}

/// A page that is opened from here would otherwise run as one of the hub's own.
fn harmless(response: &mut Response) {
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_DISPOSITION, "attachment"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
    ] {
        response.headers_mut().insert(name, HeaderValue::from_static(value));
    }
}
