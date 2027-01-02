use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_files::Files;
use huxflux_kernel::Result;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    connections_a2a_model::{artifact, pull_requests, summary, task},
    connections_model::Progress,
    connections_results::{MOST_BYTES, Made, made_for, pulls_for},
};

/// All files of one task together.
const MOST_IN_TASK: u64 = 4 * MOST_BYTES;

pub(crate) fn with_results(connection: &Connection, files: &Files, progress: &Progress) -> Result<Value> {
    let mut task = task(progress);
    let results = results(connection, files, progress)?;
    if let Some(task) = task.as_object_mut().filter(|_| !results.is_empty()) {
        task.insert("artifacts".into(), json!(results));
    }
    Ok(task)
}

/// In the order in which someone should read them.
pub(crate) fn results(connection: &Connection, files: &Files, progress: &Progress) -> Result<Vec<Value>> {
    let mut results: Vec<_> = summary(progress).into_iter().collect();
    results.extend(pull_requests(&pulls_for(connection, &progress.request)?));
    let mut room = MOST_IN_TASK;
    for made in made_for(connection, &progress.request)? {
        results.push(with_files(files, &made, &mut room)?);
    }
    Ok(results)
}

fn with_files(files: &Files, made: &Made, room: &mut u64) -> Result<Value> {
    let (mut parts, mut left_out) = (Vec::new(), Vec::new());
    for file in &made.files {
        if file.size > MOST_BYTES.min(*room) {
            left_out.push(file.path.as_str());
            continue;
        }
        *room -= file.size;
        let (field, content) = match String::from_utf8(file.content(files)?) {
            Ok(text) => ("text", text),
            Err(other) => ("raw", BASE64_STANDARD.encode(other.as_bytes())),
        };
        parts.push(json!({ field: content, "filename": file.path, "mediaType": file.media_type }));
    }
    if parts.is_empty() {
        parts.push(json!({ "text": made.text }));
    }
    Ok(artifact(made, &parts, &left_out))
}
