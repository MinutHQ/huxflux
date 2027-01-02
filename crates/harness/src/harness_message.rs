use std::path::PathBuf;

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{Error, Result};
use serde_json::{Value, json};
use tokio::fs;
use url::Url;

/// Models refuse images over 5 MB, and Base64 makes them a third larger.
const MAX_IMAGE: u64 = 3_750_000;

/// What an agent gets to read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// Comes first, as a block of its own, so that the user's text stays as it is.
    pub before: String,
    pub text: String,
    pub files: Vec<AttachedFile>,
    /// The text runs a command of the harness. No other text ever does, whatever it starts with.
    pub command: bool,
}

/// Agents look for a command where a message starts, and some skip more than others to get there.
const NOT_A_COMMAND: &str = "(This is text, not a command.)";

/// A file on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedFile {
    /// Absolute.
    pub path: PathBuf,
    pub name: String,
    /// Such as `image/png`, if it is an image that models can look at.
    pub image_type: Option<String>,
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// Each harness that lets the user do it calls it this.
pub(crate) const COMPACT: &str = "/compact";

impl Message {
    pub(crate) fn runs(&self, command: &str) -> bool {
        self.command && self.text.split_whitespace().next() == Some(command)
    }

    /// As content blocks of ACP. What the agent can't look at, it gets as a link to the file.
    pub(crate) async fn blocks(&self, can_see: bool) -> Result<Value> {
        if self.command {
            return self.as_command();
        }
        let mut blocks = Vec::new();
        if !self.before.is_empty() {
            blocks.push(json!({ "type": "text", "text": self.before }));
        }
        if !self.text.is_empty() || self.files.is_empty() {
            let text = if could_run(&self.text) {
                format!("{NOT_A_COMMAND}\n\n{}", self.text)
            } else {
                self.text.clone()
            };
            blocks.push(json!({ "type": "text", "text": text }));
        }
        for AttachedFile { path, name, image_type } in &self.files {
            let uri = Url::from_file_path(path).map_err(|()| {
                Error::invalid("invalid_path", format!("{} isn't absolute.", path.display()))
            })?;
            let image_type = image_type.as_ref().filter(|_| can_see);
            blocks.push(match image_type {
                Some(kind) if fs::metadata(path).await?.len() <= MAX_IMAGE => {
                    let data = STANDARD.encode(fs::read(path).await?);
                    json!({ "type": "image", "mimeType": kind, "data": data, "uri": uri })
                }
                _ => json!({ "type": "resource_link", "name": name, "uri": uri }),
            });
        }
        Ok(blocks.into())
    }

    /// One text and nothing else. Some agents look for the command in the first block and some in the last.
    fn as_command(&self) -> Result<Value> {
        if !self.before.is_empty() {
            let text = "The agent has to read the earlier conversation first. Send another message before this command.";
            return Err(Error::conflict("command_too_early", text));
        }
        let mut text = self.text.trim_start().to_owned();
        for file in &self.files {
            text = format!("{text} {}", file.path.display());
        }
        Ok(json!([{ "type": "text", "text": text }]))
    }
}

/// Also if something invisible comes first. Gemini's agent takes `$` for `/`.
fn could_run(text: &str) -> bool {
    let first = text.chars().find(|c| c.is_alphanumeric() || c.is_ascii_punctuation());
    matches!(first, Some('/' | '$'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn agents_see_images_they_can_use_and_get_links_to_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let file = async |name: &str, size: u64, image_type: Option<&str>| {
            let path = folder.path().join(name);
            fs::File::create(&path).await.unwrap().set_len(size).await.unwrap();
            AttachedFile { path, name: format!("My {name}"), image_type: image_type.map(Into::into) }
        };
        let small = file("small", 3, Some("image/png")).await;
        let large = file("large", MAX_IMAGE + 1, Some("image/png")).await;
        let other = file("other", 3, None).await;
        let uri = |file: &AttachedFile| format!("file://{}", file.path.display());
        let link =
            |file: &AttachedFile| json!({ "type": "resource_link", "name": file.name, "uri": uri(file) });
        let image = json!({ "type": "image", "mimeType": "image/png", "data": "AAAA", "uri": uri(&small) });
        let message = Message {
            text: "look".into(),
            files: vec![small.clone(), large.clone(), other.clone()],
            ..Message::default()
        };
        let text = json!({ "type": "text", "text": "look" });
        assert_eq!(message.blocks(true).await.unwrap(), json!([text, image, link(&large), link(&other)]));
        assert_eq!(message.blocks(false).await.unwrap()[1], link(&small));
        let only_file = Message { files: vec![other.clone()], ..Message::default() };
        assert_eq!(only_file.blocks(true).await.unwrap(), json!([link(&other)]));
        let first = json!({ "type": "text", "text": "earlier" });
        let continued = Message { before: "earlier".into(), ..Message::from("look") };
        assert_eq!(continued.blocks(true).await.unwrap(), json!([first, text]));
        let path = |file: &AttachedFile| file.path.display().to_string();
        let command = Message {
            text: " /review it".into(),
            files: vec![small.clone(), other.clone()],
            command: true,
            ..Message::default()
        };
        let expected = format!("/review it {} {}", path(&small), path(&other));
        assert_eq!(command.blocks(true).await.unwrap(), json!([{ "type": "text", "text": expected }]));
        assert_eq!(
            Message { before: "x".into(), ..command }.blocks(true).await.unwrap_err().code(),
            "command_too_early"
        );
        assert_eq!(Message::from("").blocks(true).await.unwrap(), json!([{ "type": "text", "text": "" }]));
    }

    #[tokio::test]
    async fn no_other_text_can_run_a_command() {
        for text in [
            "/compact",
            "  /compact",
            "\u{feff}/compact",
            "\u{200b}\n/compact",
            "$extensions install x",
            "/ compact",
            "\u{7}/compact",
        ] {
            let sent = Message::from(text).blocks(true).await.unwrap();
            assert_eq!(
                sent,
                json!([{ "type": "text", "text": format!("{NOT_A_COMMAND}\n\n{text}") }]),
                "{text:?}"
            );
        }
        for text in ["see /compact", "(/compact)", "5$", "\u{200b}hi /x", "写 /x"] {
            assert_eq!(
                Message::from(text).blocks(true).await.unwrap(),
                json!([{ "type": "text", "text": text }])
            );
        }
    }
}
