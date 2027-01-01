use axum::{
    Extension, Json,
    body::Bytes,
    extract::{DefaultBodyLimit, FromRequestParts, Request, State, rejection::BytesRejection},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_SECURITY_POLICY, CONTENT_TYPE},
        header::{REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use huxflux_access::{authenticate_client, bearer};
use huxflux_kernel::{Error, ErrorKind, FileHash, Result};
use huxflux_machines::authenticate;
use huxflux_web::{Binary, Body, Failed, Id, Query, Web};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeFile;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{add_part::add_part, start_upload::start_upload},
    files_disk::Files,
    files_model::{StoredFile, Upload, Who, disposition, file_not_found, place},
    files_store,
};

/// Held in memory while it arrives.
const MAX_PART: usize = 4 * 1024 * 1024;
const MAX_AT_ONCE: usize = 100;

/// Clients and machines both use these, so each checks the token itself. They need an `Extension` with `Files`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(start))
        .routes(routes!(send_part))
        .routes(routes!(download))
        .layer(DefaultBodyLimit::max(MAX_PART))
}

impl FromRequestParts<Web> for Who {
    type Rejection = Failed;

    async fn from_request_parts(parts: &mut Parts, web: &Web) -> Result<Self, Failed> {
        let token = bearer(&parts.headers)?.to_owned();
        let who = web.store.read(move |connection| match authenticate_client(connection, &token) {
            Ok(_) => Ok(Self::User),
            Err(error) if error.kind() == ErrorKind::Unauthenticated => {
                // The first error, because most who read it have a client.
                authenticate(connection, &token).map(|machine| Self::Machine(machine.id)).map_err(|_| error)
            }
            Err(error) => Err(error),
        });
        Ok(who.await?)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
struct StartUploads {
    /// At most 100.
    files: Vec<FileToUpload>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct FileToUpload {
    hash: FileHash,
    size: u64,
}

#[derive(Debug, Serialize, ToSchema)]
struct Uploads {
    /// In the order of the request.
    files: Vec<Upload>,
    /// The most bytes to send in one part.
    max_part: usize,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Download {
    /// The name to save it under.
    name: Option<String>,
}

/// Start uploads, or find out how to continue them.
///
/// Files are known by the SHA-256 of their content. What the hub already has from you needs no upload.
#[utoipa::path(post, path = "/v1/uploads", tag = "files", request_body = StartUploads,
    responses((status = 200, body = Uploads)))]
async fn start(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    who: Who,
    Body(new, _): Body<StartUploads>,
) -> Result<Json<Uploads>, Failed> {
    if new.files.len() > MAX_AT_ONCE {
        let text = format!("Start at most {MAX_AT_ONCE} uploads at once.");
        return Err(Error::invalid("too_many_files", text).into());
    }
    let mut uploads = Vec::new();
    for FileToUpload { hash, size } in new.files {
        uploads.push(start_upload(&files, &web.store, who, hash, size).await?);
    }
    Ok(Json(Uploads { files: uploads, max_part: MAX_PART }))
}

/// Send the next part of a file.
///
/// Put its place in `Content-Range`, such as `bytes 0-99/250`. Leave that out to send the whole file.
#[utoipa::path(put, path = "/v1/uploads/{hash}", tag = "files",
    params(("hash" = FileHash, Path), ("content-range" = Option<String>, Header)),
    request_body(content = Binary, content_type = "application/octet-stream"),
    responses((status = 200, body = Upload)))]
async fn send_part(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    who: Who,
    Id(hash): Id<FileHash>,
    headers: HeaderMap,
    content: Result<Bytes, BytesRejection>,
) -> Result<Json<Upload>, Failed> {
    let content = content.map_err(|rejection| match rejection.status() {
        StatusCode::PAYLOAD_TOO_LARGE => {
            Error::invalid("part_too_large", format!("Send at most {MAX_PART} bytes in one part."))
        }
        _ => Error::invalid("invalid_body", rejection.body_text()),
    })?;
    let range = headers.get(CONTENT_RANGE).map(|range| range.to_str().unwrap_or_default());
    let place = place(range, content.len() as u64)?;
    // It goes on when the client disconnects.
    let added =
        web.tasks.spawn(async move { add_part(&files, &web.store, who, hash, place, &content).await });
    Ok(Json(added.await.map_err(Error::internal)??))
}

/// Download a file, or a part of it with `Range`.
#[utoipa::path(get, path = "/v1/files/{hash}", tag = "files", params(("hash" = FileHash, Path), Download),
    responses((status = 200, body = Binary, content_type = "application/octet-stream"),
        (status = 206, description = "The part that `Range` asked for")))]
async fn download(
    State(web): State<Web>,
    Extension(files): Extension<Files>,
    who: Who,
    Id(hash): Id<FileHash>,
    Query(Download { name }): Query<Download>,
    request: Request,
) -> Result<Response, Failed> {
    let found = web.store.read(move |connection| files_store::file_for(connection, who, hash));
    let file = found.await?.ok_or_else(file_not_found)?;
    let mut response = files.content(hash, request).await?;
    make_harmless(&mut response, &file, name.as_deref())?;
    Ok(response)
}

impl Files {
    /// The content without a type, or the part of it that `request` asks for. The caller has checked who asks, and
    /// adds the headers that make it safe.
    pub async fn content(&self, hash: FileHash, request: Request) -> Result<Response> {
        let response = ServeFile::new(self.path(hash)).try_call(request).await.map_err(Error::internal)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Err(Error::internal(anyhow::anyhow!("the content of {hash} is missing")));
        }
        Ok(response.into_response())
    }
}

/// Files come from anywhere, so nothing in the answer may run.
fn make_harmless(response: &mut Response, file: &StoredFile, name: Option<&str>) -> Result<()> {
    let shown = disposition(file.media_type.is_some(), name);
    let media_type = file.media_type.as_deref().unwrap_or("application/octet-stream");
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_str(media_type).map_err(Error::internal)?);
    headers.insert(CONTENT_DISPOSITION, HeaderValue::from_str(&shown).map_err(Error::internal)?);
    // Or a browser guesses a type.
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // The content of an address never changes.
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    Ok(())
}
