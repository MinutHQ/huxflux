use axum::{
    Extension,
    extract::{Request, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use huxflux_files::{Files, ZipEntry, attachment};
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_policy::Caller;
use huxflux_web::{Binary, Failed, Id, Query, Web};
use serde::Deserialize;

use crate::artifacts_queries::{find, manifest_for};

const LONGEST_NAME: usize = 100;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct Exported {
    /// The newest one if it is missing.
    version: Option<u32>,
}

/// Download a version as it is, to open it without this hub.
///
/// Several files are a `.zip`. **A page opened from there isn't isolated:** tell the user that it can use the network.
#[utoipa::path(get, path = "/v1/artifacts/{id}/export", tag = "artifacts",
    params(("id" = ArtifactId, Path), Exported),
    responses((status = 200, body = Binary, content_type = "application/octet-stream")))]
pub(crate) async fn export(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(files): Extension<Files>,
    Id(id): Id<ArtifactId>,
    Query(Exported { version }): Query<Exported>,
    request: Request,
) -> Result<Response, Failed> {
    let read = web.store.read(move |connection| {
        let artifact = find(connection, caller, id)?;
        Ok(manifest_for(connection, caller, id, version.unwrap_or(artifact.version))?.0)
    });
    let manifest = read.await?;
    let mut entries = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let hash = file.sha256.parse().map_err(Error::internal)?;
        entries.push(ZipEntry { path: file.path.clone(), hash, size: file.size });
    }
    let (mut response, ending) = if let [one] = &entries[..] {
        (files.content(one.hash, request).await?, ending(&one.path))
    } else {
        let (body, length) = files.zip(entries)?;
        (([(header::CONTENT_LENGTH, length)], body).into_response(), ".zip")
    };
    let name = attachment(&format!("{}{ending}", file_name(&manifest.title)));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&name).map_err(Error::internal)?);
    // Files come from anywhere, so nothing in the answer may run.
    for (name, value) in [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        (header::CACHE_CONTROL, "private, no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

/// `.html` of `pages/index.html`.
fn ending(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rfind('.').filter(|at| *at > 0).and_then(|at| name.get(at..)).unwrap_or_default()
}

/// A title as a name that every system allows.
fn file_name(title: &str) -> String {
    let allowed = |letter: char| {
        let is_wrong =
            letter.is_control() || matches!(letter, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
        if is_wrong { '-' } else { letter }
    };
    let name: String = title.chars().map(allowed).take(LONGEST_NAME).collect();
    let name = name.trim_matches(|letter: char| letter == '.' || letter.is_whitespace());
    if name.is_empty() { "artifact".into() } else { name.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_name_that_every_system_allows() {
        for (title, expected) in [
            ("Sales 2026", "Sales 2026"),
            ("../../etc/passwd", "-..-etc-passwd"),
            ("a: \"b\"?", "a- -b--"),
            (".hidden. ", "hidden"),
            ("...", "artifact"),
            ("", "artifact"),
            ("För 🌻", "För 🌻"),
        ] {
            assert_eq!(file_name(title), expected);
        }
        assert_eq!(file_name(&"é".repeat(300)).chars().count(), LONGEST_NAME);
    }

    #[test]
    fn one_file_keeps_its_ending() {
        for (path, expected) in [("a/b.html", ".html"), ("a.b/c", ""), (".env", ""), ("a.tar.gz", ".gz")] {
            assert_eq!(ending(path), expected, "{path}");
        }
    }
}
