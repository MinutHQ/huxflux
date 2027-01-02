//! What an artifact can be. The built-in kinds are declared in the way that plugins will declare theirs.

use huxflux_commonartifacts::{PackedFile, media_type};
use huxflux_kernel::{Error, Result};
use serde::Serialize;
use utoipa::ToSchema;

/// Whether it consists of files, or is something that runs. So far, all consist of files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Stored,
}

/// Who draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ShownBy)]
pub enum Shown {
    /// The client itself, from the files. It never treats anything in them as code.
    ByClient,
    /// The page itself, in an isolated frame. Ask for an address with `view`.
    InFrame,
    /// Nobody. It can be downloaded.
    AsDownload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    pub form: Form,
    pub shown: Shown,
    /// The media types that it can open first. Empty for any.
    #[schema(value_type = Vec<String>)]
    pub entries: &'static [&'static str],
    /// Whether it is only that one file.
    pub single: bool,
}

/// Fits everything.
const FILE: Kind = Kind {
    id: "file",
    name: "File",
    form: Form::Stored,
    shown: Shown::AsDownload,
    entries: &[],
    single: false,
};

const KINDS: &[Kind] = &[
    Kind {
        id: "html",
        name: "Web page",
        form: Form::Stored,
        shown: Shown::InFrame,
        entries: &["text/html", "image/svg+xml"],
        single: false,
    },
    Kind {
        id: "markdown",
        name: "Document",
        form: Form::Stored,
        shown: Shown::ByClient,
        entries: &["text/markdown"],
        single: false,
    },
    Kind {
        id: "image",
        name: "Picture",
        form: Form::Stored,
        shown: Shown::ByClient,
        entries: &["image/png", "image/jpeg", "image/gif", "image/webp"],
        single: true,
    },
    FILE,
];

/// The more special ones first.
pub fn kinds() -> &'static [Kind] {
    KINDS
}

pub fn kind_named(id: &str) -> Result<&'static Kind> {
    KINDS.iter().find(|kind| kind.id == id).ok_or_else(|| {
        let known: Vec<_> = KINDS.iter().map(|kind| kind.id).collect();
        Error::invalid("unknown_kind", format!("There is no kind {id}, only {}.", known.join(", ")))
    })
}

/// The kind for files with these paths, if the agent doesn't say.
pub(crate) fn guess(paths: &[&str]) -> &'static Kind {
    let fits = |kind: &&Kind| {
        let mut types = paths.iter().map(|path| media_type(path));
        (!kind.single || paths.len() == 1) && types.any(|media_type| kind.opens(media_type))
    };
    KINDS.iter().find(fits).unwrap_or(&FILE)
}

impl Kind {
    pub(crate) fn opens(&self, media_type: &str) -> bool {
        self.entries.is_empty() || self.entries.contains(&media_type)
    }

    /// The file to open. `index.html` always is one, otherwise it is the first that fits.
    pub(crate) fn entry(&self, files: &[PackedFile]) -> Result<String> {
        if self.single && files.len() != 1 {
            let text = format!("The kind {} is exactly one file, but there are {}.", self.id, files.len());
            return Err(Error::invalid("wrong_files", text));
        }
        let index = files.iter().find(|file| file.path == "index.html");
        let first = files.iter().find(|file| self.opens(&file.media_type));
        let entry = index.filter(|file| self.opens(&file.media_type)).or(first);
        entry.map(|file| file.path.clone()).ok_or_else(|| {
            let text = format!("The kind {} needs a file with {}.", self.id, self.entries.join(" or "));
            Error::invalid("wrong_files", text)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, media_type: &str) -> PackedFile {
        PackedFile { path: path.into(), media_type: media_type.into(), size: 1, sha256: String::new() }
    }

    #[test]
    fn the_files_tell_the_kind() {
        for (paths, expected) in [
            (vec!["data.json", "index.html", "a.md"], "html"),
            (vec!["drawing.svg"], "html"),
            (vec!["report.md", "a.png"], "markdown"),
            (vec!["a.png"], "image"),
            (vec!["a.png", "b.png"], "file"),
            (vec!["a.zip"], "file"),
            (vec![], "file"),
        ] {
            assert_eq!(guess(&paths).id, expected, "{paths:?}");
        }
    }

    #[test]
    fn a_kind_opens_only_what_it_can_show() {
        let entry = |kind: &str, files: &[PackedFile]| {
            kind_named(kind).unwrap().entry(files).map_err(|error| error.code())
        };
        let page = [file("a.html", "text/html"), file("index.html", "text/html")];
        assert_eq!(entry("html", &page), Ok("index.html".into()));
        assert_eq!(entry("html", &page[..1]), Ok("a.html".into()));
        assert_eq!(entry("html", &[file("index.html", "image/png")]), Err("wrong_files"));
        assert_eq!(entry("image", &[file("a.png", "application/octet-stream")]), Err("wrong_files"));
        assert_eq!(entry("image", &[file("a.svg", "image/svg+xml")]), Err("wrong_files"));
        assert_eq!(entry("image", &[file("a", "image/png"), file("b", "image/png")]), Err("wrong_files"));
        assert_eq!(entry("markdown", &page), Err("wrong_files"));
        assert_eq!(entry("file", &[file("a", "text/html")]), Ok("a".into()));
        assert_eq!(entry("file", &[]), Err("wrong_files"));
        assert_eq!(kind_named("model").err().unwrap().code(), "unknown_kind");
    }
}
