use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::{
    check_path,
    collection::{Collection, MOST_COLLECTIONS, is_collection_name},
};

pub const FORMAT: u32 = 1;
/// All others have a domain in reverse.
const KINDS: [&str; 8] = ["markdown", "html", "image", "video", "model", "pdf", "table", "file"];
/// The largest number that every language reads exactly.
const LARGEST: u64 = (1 << 53) - 1;

/// Whether a new manifest can have this kind. One that someone else has made can have any.
pub fn is_kind(kind: &str) -> bool {
    let is_part = |part: &str| !part.is_empty() && !part.contains(char::is_whitespace);
    KINDS.contains(&kind) || (kind.contains('.') && kind.split('.').all(is_part))
}

/// Describes one version. It names every file by its hash, so its own hash proves the whole content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: u32,
    /// Such as `markdown`, or `com.acme.molecule` for one that isn't part of the protocol.
    pub kind: String,
    pub title: String,
    /// The path of the file to open.
    pub entry: String,
    pub files: Vec<PackedFile>,
    /// What it shows, for whoever can't see it.
    pub text: String,
    /// The path of a small picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Hosts that it wants to reach. Not a permission.
    #[serde(default)]
    pub network: Vec<String>,
    /// A claim, which nobody has checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<Maker>,
    /// What the page saves at the artifact's home, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<BTreeMap<String, Collection>>,
    /// From a newer version of the protocol.
    #[serde(flatten)]
    #[schema(ignore)]
    pub more: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PackedFile {
    pub path: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Maker {
    pub name: String,
}

/// A manifest that will never change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub id: String,
    /// Keep exactly these.
    pub json: String,
}

/// Why something isn't a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable(String),
    Format(u32),
    WrongId,
    Path(String),
    Twice(String),
    Missing(String),
    Hash(String),
    /// Larger than some languages can count.
    Size(String),
    Kind(String),
    Empty(&'static str),
    Collection(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "This is not a manifest: {why}"),
            Self::Format(format) => write!(f, "Format {format} isn't known here."),
            Self::WrongId => f.write_str("The manifest doesn't fit its ID."),
            Self::Path(path) => write!(f, "{path:?} can't be the path of a file in an artifact."),
            Self::Twice(path) => write!(f, "There are two files called {path}."),
            Self::Missing(path) => write!(f, "{path} isn't among the files."),
            Self::Hash(path) => write!(f, "The hash of {path} isn't a SHA-256."),
            Self::Size(path) => write!(f, "The size of {path} is too large."),
            Self::Kind(kind) => write!(f, "{kind:?} isn't a kind that is known, or a domain in reverse."),
            Self::Empty(what) => write!(f, "The {what} is missing."),
            Self::Collection(name) => write!(f, "`data` can't have {name:?} like this."),
        }
    }
}

impl std::error::Error for Problem {}

impl Manifest {
    pub fn file(&self, path: &str) -> Option<&PackedFile> {
        self.files.iter().find(|file| file.path == path)
    }

    pub fn size(&self) -> u64 {
        self.files.iter().fold(0, |sum, file| sum.saturating_add(file.size))
    }

    /// `None` if this version doesn't use the name, whatever earlier ones did.
    pub fn collection(&self, name: &str) -> Option<&Collection> {
        self.data.as_ref()?.get(name)
    }

    fn check(&self) -> Result<(), Problem> {
        if self.format != FORMAT {
            return Err(Problem::Format(self.format));
        }
        for (what, text) in [("kind", &self.kind), ("title", &self.title), ("text", &self.text)] {
            if text.trim().is_empty() {
                return Err(Problem::Empty(what));
            }
        }
        let mut paths = BTreeSet::new();
        for file in &self.files {
            check_path(&file.path)?;
            if !paths.insert(&file.path) {
                return Err(Problem::Twice(file.path.clone()));
            }
            let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
            if file.sha256.len() != 64 || !file.sha256.bytes().all(is_digit) {
                return Err(Problem::Hash(file.path.clone()));
            }
            if file.size > LARGEST {
                return Err(Problem::Size(file.path.clone()));
            }
        }
        for path in [Some(&self.entry), self.preview.as_ref()].into_iter().flatten() {
            if !paths.contains(path) {
                return Err(Problem::Missing(path.clone()));
            }
        }
        for (at, (name, collection)) in self.data.iter().flatten().enumerate() {
            if at >= MOST_COLLECTIONS || !is_collection_name(name) || !collection.is_possible() {
                return Err(Problem::Collection(name.chars().take(100).collect()));
            }
        }
        Ok(())
    }

    pub fn seal(&self) -> Result<Sealed, Problem> {
        self.check()?;
        if !is_kind(&self.kind) {
            return Err(Problem::Kind(self.kind.chars().take(100).collect()));
        }
        let json = serde_json::to_string(self).map_err(|error| Problem::Unreadable(error.to_string()))?;
        Ok(Sealed { id: sha256(json.as_bytes()), json })
    }

    pub fn open(id: &str, json: &str) -> Result<Self, Problem> {
        if sha256(json.as_bytes()) != id {
            return Err(Problem::WrongId);
        }
        Self::receive(json).map(|(manifest, _)| manifest)
    }

    /// Reads one that someone sends, and keeps its exact bytes.
    pub fn receive(json: &str) -> Result<(Self, Sealed), Problem> {
        let unreadable = |error: serde_json::Error| Problem::Unreadable(error.to_string());
        let manifest: Self = serde_json::from_str(json).map_err(unreadable)?;
        // The library for JSON also takes a list of values in place of an object.
        let raw: Value = serde_json::from_str(json).map_err(unreadable)?;
        let files = raw.get("files").and_then(Value::as_array).into_iter().flatten();
        if files.chain(raw.get("madeBy")).any(Value::is_array) {
            return Err(Problem::Unreadable("a list in place of an object".into()));
        }
        manifest.check()?;
        Ok((manifest, Sealed { id: sha256(json.as_bytes()), json: json.into() }))
    }
}

/// As lowercase hexadecimal digits, which is how the protocol writes every hash.
pub fn sha256(content: &[u8]) -> String {
    Sha256::digest(content).iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> PackedFile {
        PackedFile { path: path.into(), media_type: "text/html".into(), size: 5, sha256: "a".repeat(64) }
    }

    fn manifest() -> Manifest {
        Manifest {
            format: FORMAT,
            kind: "html".into(),
            title: "Sales".into(),
            entry: "index.html".into(),
            files: vec![file("index.html"), file("a/app.js")],
            text: "Sales per region.".into(),
            preview: None,
            network: Vec::new(),
            made_by: Some(Maker { name: "Report agent".into() }),
            data: None,
            more: Map::new(),
        }
    }

    #[test]
    fn the_id_proves_the_whole_content() {
        let sealed = manifest().seal().unwrap();
        assert_eq!(sealed.id, "9680b3b5f9ec6323d4ce93df0510caa4a464f581456a2bd3a21338adc2da8ed6");
        assert!(sealed.json.contains(r#""madeBy":{"name":"Report agent"}"#), "{}", sealed.json);
        assert_eq!(Manifest::open(&sealed.id, &sealed.json), Ok(manifest()));
        assert_eq!(manifest().size(), 10);
        let changed = sealed.json.replace("aaaa\"", "aaab\"");
        assert_eq!(Manifest::open(&sealed.id, &changed), Err(Problem::WrongId));
        let mut other = manifest();
        other.files[1].size += 1;
        assert_ne!(other.seal().unwrap().id, sealed.id);
    }

    #[test]
    fn what_a_newer_version_adds_is_kept() {
        let json = manifest().seal().unwrap().json.replacen('{', r#"{"later":[1],"#, 1);
        let opened = Manifest::open(&sha256(json.as_bytes()), &json).unwrap();
        assert_eq!(opened.more["later"], serde_json::json!([1]));
        assert!(opened.seal().unwrap().json.contains(r#""later":[1]"#));
    }

    #[test]
    fn a_broken_package_is_never_sealed_or_opened() {
        let with = |change: fn(&mut Manifest)| {
            let mut wrong = manifest();
            change(&mut wrong);
            let json = serde_json::to_string(&wrong).unwrap();
            let opened = Manifest::open(&sha256(json.as_bytes()), &json).unwrap_err();
            assert_eq!(wrong.seal().unwrap_err(), opened);
            opened
        };
        assert_eq!(with(|wrong| wrong.format = 2), Problem::Format(2));
        assert_eq!(with(|wrong| wrong.text = " ".into()), Problem::Empty("text"));
        assert_eq!(with(|wrong| wrong.entry = "app.js".into()), Problem::Missing("app.js".into()));
        assert_eq!(with(|wrong| wrong.preview = Some("p.png".into())), Problem::Missing("p.png".into()));
        assert_eq!(with(|wrong| wrong.files.push(file("index.html"))), Problem::Twice("index.html".into()));
        assert_eq!(with(|wrong| wrong.files.push(file("../x"))), Problem::Path("../x".into()));
        assert_eq!(with(|wrong| wrong.files[0].sha256 = "A".repeat(64)), Problem::Hash("index.html".into()));
        assert_eq!(with(|wrong| wrong.files[0].size = 1 << 53), Problem::Size("index.html".into()));
        assert_eq!(with(|wrong| wrong.files.clear()), Problem::Missing("index.html".into()));
        assert!(matches!(Manifest::open(&sha256(b"{"), "{"), Err(Problem::Unreadable(_))));
    }

    #[test]
    fn a_page_says_what_it_saves() {
        let with = |data: Value| {
            let mut json: Value = serde_json::from_str(&manifest().seal().unwrap().json).unwrap();
            json["data"] = data;
            Manifest::receive(&json.to_string()).map(|(manifest, _)| manifest)
        };
        let read = with(serde_json::json!({ "votes": { "onePerPerson": true, "later": 1 } })).unwrap();
        let votes = read.collection("votes").unwrap();
        assert!(votes.one_per_person && votes.more["later"] == 1 && read.collection("answers").is_none());
        for wrong in [
            serde_json::json!({ "a/b": {} }),
            serde_json::json!({ "": {} }),
            serde_json::json!({ "tasks": { "see": "own", "change": "all" } }),
        ] {
            assert!(matches!(with(wrong.clone()), Err(Problem::Collection(_))), "{wrong}");
        }
        let many: Map<_, _> = (0..51).map(|at| (format!("c{at}"), serde_json::json!({}))).collect();
        assert!(with(many.into()).is_err());
        assert!(with(serde_json::json!({ "votes": { "see": "some" } })).is_err());
    }
}
