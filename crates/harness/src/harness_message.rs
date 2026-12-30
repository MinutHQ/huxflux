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
}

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

impl Message {
    /// As content blocks of ACP. What the agent can't look at, it gets as a link to the file.
    pub(crate) async fn blocks(&self, can_see: bool) -> Result<Value> {
        let mut blocks = Vec::new();
        if !self.before.is_empty() {
            blocks.push(json!({ "type": "text", "text": self.before }));
        }
        if !self.text.is_empty() || self.files.is_empty() {
            blocks.push(json!({ "type": "text", "text": self.text }));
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
        assert_eq!(Message::from("").blocks(true).await.unwrap(), json!([{ "type": "text", "text": "" }]));
    }
}
