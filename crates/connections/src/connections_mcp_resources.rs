//! The files of artifacts as resources of MCP.

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::{ArtifactId, ConnectionId, Error, Result};
use huxflux_policy::Caller;
use serde_json::{Value, json};

use crate::{
    connections_follow::Desk,
    connections_results::{MOST_BYTES, Made, described, made_by},
};

const START: &str = "huxflux://artifacts/";

fn address(made: &Made, path: &str) -> String {
    format!("{START}{}/{}/{path}", made.id, made.version)
}

fn read_address(uri: &str) -> Option<(ArtifactId, u32, &str)> {
    let mut parts = uri.strip_prefix(START)?.splitn(3, '/');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?))
}

/// The main file of each. The others are found through `get_request`.
pub(crate) async fn listed(desk: &Desk, me: ConnectionId) -> Result<Value> {
    let made = desk.read(me, move |connection| made_by(connection, me)).await?;
    let shown = |one: &Made| {
        let file = one.file(None).ok()?;
        Some(json!({
            "uri": address(one, &one.entry), "name": one.entry, "title": one.title,
            "description": one.text, "mimeType": file.media_type, "size": file.size,
        }))
    };
    let resources: Vec<_> = made.iter().filter_map(shown).collect();
    Ok(json!({ "resources": resources, "ttlMs": 0, "cacheScope": "private" }))
}

pub(crate) async fn read(desk: &Desk, me: ConnectionId, uri: String) -> Result<Value> {
    let files = desk.files.clone();
    let content = desk.read(me, move |connection| {
        let missing = || Error::not_found("artifact_not_found", "There is no such resource.");
        let (id, version, path) = read_address(&uri).ok_or_else(missing)?;
        let made = described(connection, Caller::Outside(me), id, Some(version))?;
        let file = made.file(Some(path))?;
        if file.size > MOST_BYTES {
            let text = format!("This file has {} bytes. The most is {MOST_BYTES}.", file.size);
            return Err(Error::invalid("too_large", text));
        }
        let mut content = json!({ "uri": uri, "mimeType": file.media_type });
        let (field, value) = match String::from_utf8(file.content(&files)?) {
            Ok(text) => ("text", text),
            Err(other) => ("blob", BASE64_STANDARD.encode(other.as_bytes())),
        };
        if let Some(content) = content.as_object_mut() {
            content.insert(field.into(), json!(value));
        }
        Ok(json!({ "contents": [content], "ttlMs": 0, "cacheScope": "private" }))
    });
    content.await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_names_one_file_of_one_version() {
        let id = ArtifactId::generate();
        let uri = format!("{START}{id}/3/a/b.md");
        assert_eq!(read_address(&uri), Some((id, 3, "a/b.md")));
        for wrong in ["file:///etc/passwd", START, &format!("{START}{id}"), &format!("{START}{id}/x/a")] {
            assert_eq!(read_address(wrong), None, "{wrong}");
        }
    }
}
