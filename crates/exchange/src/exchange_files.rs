//! Files and versions between this hub and another server. Everything that arrives is checked by its hash.

use axum::{body::Body, extract::Request};
use huxflux_commonartifacts::{Manifest, Missing, PackedFile, Upload, elsewhere};
use huxflux_files::{Files, Who, file_for, receive_file};
use huxflux_kernel::FileHash;
use huxflux_web::Web;
use reqwest::{
    Method, StatusCode,
    header::{CONTENT_LENGTH, HeaderName, LOCATION},
};

use crate::{
    exchange_remote::{Extra, For, Remote, answer, judged, limited},
    exchange_trouble::{Outcome, Trouble},
};

fn hash_of(file: &PackedFile) -> Outcome<FileHash> {
    file.sha256.parse().map_err(|_| Trouble::Broken("a file has no proper hash."))
}

/// The manifest of a version, and all its files saved for the user. Files that are here already aren't loaded again.
pub(crate) async fn fetch_version(
    web: &Web,
    files: &Files,
    remote: &Remote,
    artifact: &str,
    version: &str,
    who: &For,
) -> Outcome<String> {
    let request =
        remote.request(Method::GET, remote.address(&["artifacts", artifact, "versions", version])?, who);
    let text = String::from_utf8(limited(answer(request).await?).await?);
    let text = text.map_err(|_| Trouble::Broken("a manifest isn't text."))?;
    let manifest =
        Manifest::open(version, &text).map_err(|_| Trouble::Broken("a version isn't what it says it is."))?;
    for file in &manifest.files {
        let hash = hash_of(file)?;
        if web.store.read(move |connection| file_for(connection, Who::User, hash)).await?.is_none() {
            fetch_file(web, files, remote, artifact, file, who).await?;
        }
    }
    Ok(text)
}

async fn fetch_file(
    web: &Web,
    files: &Files,
    remote: &Remote,
    artifact: &str,
    file: &PackedFile,
    who: &For,
) -> Outcome<()> {
    let address = remote.address(&["artifacts", artifact, "files", &file.sha256])?;
    let first = remote.request(Method::GET, address, who).send().await.map_err(|_| Trouble::Unavailable)?;
    let response = if first.status() == StatusCode::TEMPORARY_REDIRECT {
        let place = first.headers().get(LOCATION).and_then(|place| place.to_str().ok()).unwrap_or_default();
        let place = elsewhere(&remote.server, place)?;
        // Once, and without the token.
        answer(remote.network.to(&place).get(place)).await?
    } else {
        judged(first).await?
    };
    let content = Body::from_stream(response.bytes_stream());
    let saved = receive_file(&web.store, files, Who::User, hash_of(file)?, file.size, content).await;
    saved.map_err(|error| match error.code() {
        "wrong_hash" | "wrong_size" => Trouble::Broken("a file isn't what it says it is."),
        "cut_off" => Trouble::Unavailable,
        _ => Trouble::Here(error),
    })
}

/// Sends those files that the server doesn't have yet. `place` is a space there, or the artifact itself.
pub(crate) async fn send_files(
    files: &Files,
    remote: &Remote,
    place @ [parent, id]: [&str; 2],
    manifest: &Manifest,
    who: &For,
) -> Outcome<()> {
    let all = Missing {
        sha256: manifest.files.iter().map(|file| file.sha256.clone()).collect(),
        ..Missing::default()
    };
    let path = [parent, id, "missing"];
    let missing: Missing = remote.send(Method::POST, &path, who, Some(&all), Extra::default()).await?;
    for hash in &missing.sha256 {
        // It can only ask for files of this version.
        let file = manifest.files.iter().find(|file| file.sha256 == *hash);
        let file = file.ok_or(Trouble::Broken("it asks for a file that isn't in this version."))?;
        send_file(files, remote, place, file, missing.uploads.get(hash), who).await?;
    }
    Ok(())
}

async fn send_file(
    files: &Files,
    remote: &Remote,
    [parent, id]: [&str; 2],
    file: &PackedFile,
    upload: Option<&Upload>,
    who: &For,
) -> Outcome<()> {
    let whole = Request::new(Body::empty());
    let content = files.content(hash_of(file)?, whole).await?.into_body().into_data_stream();
    let mut request = match upload {
        Some(Upload { url, headers }) => {
            let place = elsewhere(&remote.server, url)?;
            let mut request = remote.network.to(&place).put(place);
            for (name, value) in headers {
                let name: HeaderName =
                    name.parse().map_err(|_| Trouble::Broken("it wants a wrong header."))?;
                if !matches!(name.as_str(), "host" | "content-length" | "transfer-encoding" | "connection") {
                    request = request.header(name, value);
                }
            }
            request
        }
        None => remote.request(Method::PUT, remote.address(&[parent, id, "files", &file.sha256])?, who),
    };
    request = request.header(CONTENT_LENGTH, file.size).body(reqwest::Body::wrap_stream(content));
    answer(request).await.map(drop)
}
