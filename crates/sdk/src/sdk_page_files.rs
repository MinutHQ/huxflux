//! Loads the pictures, fonts and styles next to a page, for its editor. What the editor shows can't load anything by itself.

use std::collections::{HashMap, hash_map::Entry};

use base64::{Engine, prelude::BASE64_STANDARD};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use tokio::sync::Mutex as Turn;

use crate::{
    sdk_problem::Failure,
    sdk_ways::{Ask, Ways},
};

const LARGEST: u64 = 10_000_000;

#[derive(Clone, Deserialize)]
struct Manifest {
    entry: String,
    files: Vec<File>,
}

#[derive(Clone, Deserialize)]
struct File {
    path: String,
    r#type: String,
    sha256: String,
    size: u64,
}

/// What is known of the versions of one artifact.
#[derive(Default)]
pub(crate) struct PageFiles(Turn<HashMap<u32, Manifest>>);

impl PageFiles {
    /// As a `data:` address, or `None` if there is no such file, or it can't be had now.
    pub(crate) async fn load(
        &self,
        ways: &Ways,
        artifact: &str,
        version: u32,
        address: &str,
    ) -> Option<String> {
        let file = self.find(ways, artifact, version, address).await.ok()??;
        let content = ways.ask(Ask::get(format!("/v1/files/{}", file.sha256))).await.ok()?;
        Some(format!("data:{};base64,{}", file.r#type, BASE64_STANDARD.encode(content)))
    }

    async fn find(
        &self,
        ways: &Ways,
        artifact: &str,
        version: u32,
        address: &str,
    ) -> Result<Option<File>, Failure> {
        // A page asks for all its pictures at once. The first one loads the list.
        let mut known = self.0.lock().await;
        let manifest = match known.entry(version) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let path = format!("/v1/artifacts/{artifact}/versions/{version}");
                let Ok(manifest) = serde_json::from_slice(&ways.ask(Ask::get(path)).await?) else {
                    return Ok(None);
                };
                new.insert(manifest)
            }
        };
        let Some(path) = resolved(&manifest.entry, address) else { return Ok(None) };
        let file = manifest.files.iter().find(|file| file.path == path);
        Ok(file.filter(|file| file.size <= LARGEST && is_shown(&file.r#type)).cloned())
    }
}

/// Everything else has to wait for the real page.
fn is_shown(kind: &str) -> bool {
    kind.starts_with("image/") || kind.starts_with("font/") || kind.starts_with("text/css")
}

/// The path of a file of an artifact, as the page `entry` would find it. `None` if it is outside.
fn resolved(entry: &str, address: &str) -> Option<String> {
    let path = address.split(['?', '#']).next()?;
    let path = percent_decode_str(path).decode_utf8().ok()?;
    if path.is_empty() || path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<_> = entry.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_found_as_the_page_would_find_it_and_never_outside() {
        for (entry, address, expected) in [
            ("index.html", "a b.png", "a b.png"),
            ("index.html", "./img/a%20b.png?x#y", "img/a b.png"),
            ("pages/deep/a.html", "../style.css", "pages/style.css"),
        ] {
            assert_eq!(resolved(entry, address).as_deref(), Some(expected));
        }
        for wrong in ["", "/a.png", "../a.png", "x/../../a.png", "%E0%A4%A", "?a", "%2Fa"] {
            assert_eq!(resolved("index.html", wrong), None, "{wrong}");
        }
    }
}
