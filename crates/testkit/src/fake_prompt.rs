//! What the fake agent reads in a message.

#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "a small program of its own, and a missing field gives null"
)]

use serde_json::Value;

/// A message without text asks for its files.
pub(crate) fn text(prompt: &Value) -> &str {
    prompt.as_array().unwrap().iter().rev().find_map(|block| block["text"].as_str()).unwrap_or("files")
}

/// What came before the message, such as an earlier conversation.
pub(crate) fn before(prompt: &Value) -> &str {
    if prompt[1]["text"].is_string() { prompt[0]["text"].as_str().unwrap() } else { "" }
}

/// The steps, without what was added in brackets. Text that was marked as no command is only read.
pub(crate) fn script(prompt: &Value) -> String {
    let text = text(prompt);
    if let Some(text) = text.strip_prefix("(This is text, not a command.)\n\n") {
        return format!("read {}", text.replace('\n', " "));
    }
    text.split_once("\n\n(").map_or(text, |(script, _)| script).to_owned()
}

pub(crate) fn note(prompt: &Value) -> &str {
    text(prompt).split_once("\n\n(").map_or("", |(_, note)| note)
}

/// Its answer when it is asked to name some work: what follows the last "call it " there, or else "keep".
pub(crate) fn name(prompt: &Value) -> Option<String> {
    let asked = text(prompt).strip_prefix("Name this work")?;
    let name = asked.rsplit_once("call it ").map(|(_, rest)| rest.lines().next().unwrap_or_default());
    Some(name.unwrap_or("keep").to_owned())
}

/// Such as `image/gif R0lG` for an image that it can see, and `a.txt=content` for a file that it can open.
pub(crate) fn files(prompt: &Value) -> String {
    let field = |block: &Value, name: &str| block[name].as_str().unwrap().to_owned();
    let described = prompt.as_array().unwrap().iter().filter_map(|block| match block["type"].as_str() {
        Some("image") => Some(format!("{} {}", field(block, "mimeType"), field(block, "data"))),
        Some("resource_link") => {
            let path = field(block, "uri").strip_prefix("file://").unwrap().replace("%20", " ");
            Some(format!("{}={}", field(block, "name"), std::fs::read_to_string(path).unwrap()))
        }
        _ => None,
    });
    described.collect::<Vec<_>>().join(",")
}
