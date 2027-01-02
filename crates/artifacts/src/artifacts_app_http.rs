//! What an app needs to show a page itself, because a frame can't reach the hub through a relay.

use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue},
};
use huxflux_kernel::{ArtifactId, Error, Result, Token};
use huxflux_policy::Caller;
use huxflux_web::{Failed, Id, Query, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    artifacts_app_page::{answer_headers, outer},
    artifacts_policy::{page_headers, typed},
    artifacts_queries::page,
};

/// Under which addresses the app's web view lets the app answer.
#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Scheme {
    /// `huxflux-artifact://`, for web views from Apple.
    Own,
    /// `https://`, for the ones made from Chromium. The names in it don't exist on any network.
    Https,
}

impl Scheme {
    /// Another one each time, so that no page can guess the address of another.
    fn address(self) -> Result<String> {
        // Names on the internet have at most 63 letters.
        let name: String = Token::generate("view")?.hash().chars().take(32).collect();
        Ok(match self {
            Self::Own => format!("huxflux-artifact://{name}/"),
            Self::Https => format!("https://huxflux-artifact.{name}.invalid/"),
        })
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct Asked {
    /// The newest one if it is missing.
    version: Option<u32>,
    #[param(inline)]
    scheme: Scheme,
    /// The user has let this artifact save something before. Only for a page that saves something.
    #[serde(default)]
    agreed: bool,
}

/// A page that the app shows, with every address that exists for it.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AppPage {
    version: u32,
    /// To open in a web view that has nothing else in it. The app answers here with `html` and `headers`.
    address: String,
    html: String,
    headers: BTreeMap<String, String>,
    /// Behind this and in `files` is everything else that the app answers. All other addresses don't exist.
    folder: String,
    files: Vec<AppFile>,
    /// For each of the files, besides its own type.
    file_headers: BTreeMap<String, String>,
    /// Only if the page saves something.
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<AppData>,
}

/// How the page asks the app. What it asks is for `POST /v1/artifacts/{id}/data`, and the answer is for the page.
#[derive(Debug, Serialize, ToSchema)]
struct AppData {
    /// Behind this is what the page asks: JSON in base64url. The app answers, always with the status 200.
    ask: String,
    /// For each of these answers.
    headers: BTreeMap<&'static str, &'static str>,
}

#[derive(Debug, Serialize, ToSchema)]
struct AppFile {
    /// Behind `folder`, there with escapes such as `%20`.
    path: String,
    /// The `Content-Type`. Never use another one.
    content_type: String,
    /// The SHA-256 of the content, which is at `/v1/files/{hash}`.
    hash: String,
    size: u64,
}

fn plain(headers: &HeaderMap) -> Result<BTreeMap<String, String>> {
    let text = |(name, value): (&HeaderName, &HeaderValue)| {
        Ok((name.to_string(), value.to_str().map_err(Error::internal)?.to_owned()))
    };
    headers.iter().map(text).collect()
}

/// Get everything to show a web page in an app that can't open the hub's address, such as through a relay.
///
/// Read "In an app" in the README of artifacts first: what the app does decides whether this is safe.
#[utoipa::path(get, path = "/v1/artifacts/{id}/page", tag = "artifacts", params(("id" = ArtifactId, Path), Asked),
    responses((status = 200, body = AppPage)))]
pub(crate) async fn app_page(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    Query(Asked { version, scheme, agreed }): Query<Asked>,
) -> Result<Json<AppPage>, Failed> {
    let (version, manifest) = web.store.read(move |connection| page(connection, caller, id, version)).await?;
    let address = scheme.address()?;
    let folder = format!("{address}c/");
    let files = manifest.files.iter().map(|file| AppFile {
        path: file.path.clone(),
        content_type: typed(file),
        hash: file.sha256.clone(),
        size: file.size,
    });
    let outer = outer(&address, &folder, &manifest, agreed)?;
    Ok(Json(AppPage {
        version,
        html: outer.html,
        headers: plain(&outer.headers)?,
        data: outer.ask.map(|ask| AppData { ask, headers: answer_headers() }),
        files: files.collect(),
        file_headers: plain(&page_headers(&folder)?)?,
        address,
        folder,
    }))
}
