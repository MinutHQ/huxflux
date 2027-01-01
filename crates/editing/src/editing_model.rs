use huxflux_commonartifacts::By;
use huxflux_documents::Kind;
use huxflux_kernel::{ArtifactId, DocumentId, Error, Result};
use serde::Serialize;
use utoipa::ToSchema;

/// Somebody who has the artifact open in an editor.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[schema(as = ArtifactEditor)]
pub struct Editor {
    /// Loro's peer ID. One person can have several windows.
    pub editor: String,
    /// The hub says who it is, never the editor.
    pub by: By,
    /// The app or system that they use.
    pub device: String,
    /// Where they are, as their editor says it.
    pub cursor: Option<String>,
}

/// An editor that connects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opening {
    /// What it has from before, if it was connected already.
    pub document: Option<DocumentId>,
    pub editor: Option<u64>,
    /// Loro's version vector.
    pub has: Option<Vec<u8>>,
}

/// What an editor gets first.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[schema(as = EditingOpened)]
pub struct Opened {
    /// If this or `editor` is another one than before, throw away what you have, and begin with this.
    pub document: DocumentId,
    /// Who you are. Use it as Loro's peer ID.
    pub editor: String,
    /// What the document consists of, `markdown` or `html`.
    pub kind: String,
    /// The newest version of the artifact that is in it.
    pub version: u32,
    /// What you don't have yet, in Loro's format and base64.
    pub changes: String,
    /// What the hub has: Loro's version vector, in base64. Send everything that isn't in it.
    pub known: String,
    /// Everybody else who has it open.
    pub people: Vec<Editor>,
}

/// What an editor hears after that.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = EditingNews)]
pub enum News {
    /// Somebody else changed something, in Loro's format and base64.
    Changed { changes: String },
    /// Who else has it open now.
    People { people: Vec<Editor> },
    /// Where somebody is. `cursor` is what their editor sent, or missing if they are nowhere.
    Cursor { editor: String, cursor: Option<String> },
    /// What was changed up to now is in this version of the artifact.
    Saved { version: u32 },
    /// The connection ends. If `again` is true, connect again at once.
    Closed { code: String, message: String, again: bool },
}

/// The artifact and one editor in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub artifact: ArtifactId,
    pub document: DocumentId,
    pub editor: u64,
}

pub(crate) fn kind_of(kind: &str) -> Result<Kind> {
    match kind {
        "markdown" => Ok(Kind::Markdown),
        "html" => Ok(Kind::Html),
        _ => Err(Error::conflict("not_editable", "Only documents and pages can be edited so far.")),
    }
}

pub(crate) fn name_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Markdown => "markdown",
        Kind::Html => "html",
    }
}

/// The document is another one now, or this editor isn't in it.
pub(crate) fn not_open() -> Error {
    Error::conflict("not_open", "Open the document again.")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn documents_and_pages_can_be_edited_so_far() {
        for kind in ["markdown", "html"] {
            assert_eq!(kind_of(kind).map(name_of).unwrap(), kind);
        }
        for other in ["HTML", "image", "file", "Markdown", ""] {
            assert_eq!(kind_of(other).unwrap_err().code(), "not_editable", "{other}");
        }
    }

    #[test]
    fn news_say_what_they_are() {
        let shown = |news: News| serde_json::to_value(news).unwrap();
        assert_eq!(shown(News::Saved { version: 2 }), json!({ "type": "saved", "version": 2 }));
        let gone = News::Cursor { editor: "7".into(), cursor: None };
        assert_eq!(shown(gone), json!({ "type": "cursor", "editor": "7", "cursor": null }));
    }
}
