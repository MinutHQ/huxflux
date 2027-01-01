use std::collections::BTreeMap;

use huxflux_commonartifacts::{By, Collection, Rights};
use huxflux_kernel::{AgentId, ArtifactId, ArtifactKeyId, CommentId, Error, FileHash, ProjectId, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::commands::give_artifact::GivenTo;

pub(crate) const MAX_FILES: usize = 500;
pub(crate) const MAX_VERSIONS: u32 = 200;
/// Together with those that people made by editing.
pub(crate) const MAX_EDITED: u32 = 5_000;
pub(crate) const MAX_PER_AGENT: u32 = 200;
pub(crate) const MAX_COMMENTS: usize = 100;
const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 2_000;
const MAX_COMMENT: usize = 4_000;
const MAX_QUOTE: usize = 1_000;
const MAX_HIDDEN: usize = 50;
const MAX_MB: u32 = 1024;
const MAX_NAME: usize = 100;

/// Which server an artifact belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// An agent of this hub made it.
    Here,
    /// Another system pushed it to this hub.
    Received,
    /// It is a copy, and its home is another server. Comments and records are there.
    Elsewhere,
}

/// Something that an agent made for people to look at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Artifact {
    pub id: ArtifactId,
    /// What agents call it.
    pub number: u32,
    /// Such as `html`. See `/v1/kinds`.
    pub kind: String,
    pub title: String,
    /// Who made it first, and gets the comments. Missing if it came from elsewhere.
    pub agent: Option<AgentId>,
    pub project: Option<ProjectId>,
    pub origin: Origin,
    /// If this hub is its home: what the user allows their agents in other systems. If another system pushed it,
    /// this also counts for the agents of this hub.
    pub agents: Rights,
    /// The key of the system that pushed it to this hub. Its agents may read and change it until the user decides, whatever
    /// `agents` says. Missing after that.
    pub pushed_by: Option<ArtifactKeyId>,
    /// What another home allows agents to do with the versions that came from it. Missing if none did.
    pub home_agents: Option<Rights>,
    /// The number of the newest version.
    pub version: u32,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// A saved set of files, which never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ArtifactVersion)]
pub struct Version {
    pub number: u32,
    /// The SHA-256 of its manifest.
    pub hash: String,
    /// Of all files, in bytes.
    pub size: u64,
    /// Missing if no agent of this hub made it.
    pub made_by: Option<AgentId>,
    /// Who published it elsewhere, or edited it here. Always show both the agent and the person, if both are there.
    pub by: Option<By>,
    /// Everyone who edited it here since the version before. Empty if it was published.
    pub edited_by: Vec<By>,
    /// Edited from one that agents of this hub may see.
    #[serde(skip)]
    pub is_own: bool,
    /// Only its place in the history is left.
    pub deleted: bool,
    /// Only a copy of what its home has. It goes when the user loses access there.
    pub copied: bool,
    pub created_at_ms: i64,
}

impl Version {
    pub fn is_foreign(&self) -> bool {
        self.made_by.is_none() && !self.is_own
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct ArtifactDetails {
    #[serde(flatten)]
    pub artifact: Artifact,
    /// The oldest first.
    pub versions: Vec<Version>,
    /// The oldest first.
    pub comments: Vec<Comment>,
    /// Which agents and projects the user gave it to. They still need `home_agents`, or `agents` if it was pushed here.
    pub given: Vec<GivenTo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[schema(as = ArtifactComment)]
pub struct Comment {
    pub id: CommentId,
    pub version: u32,
    pub place: Option<Place>,
    pub text: String,
    /// Missing if the user wrote it in an app of this hub.
    pub by: Option<By>,
    pub resolved: bool,
    pub created_at_ms: i64,
    pub edited_at_ms: Option<i64>,
    /// Missing until it is sent to the agent.
    pub sent_at_ms: Option<i64>,
}

/// What a comment is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
#[schema(as = ArtifactPlace)]
pub enum Place {
    /// Words in the artifact.
    Quote { text: String },
    /// A part of a picture or page. Everything is a share of its width or height, from 0 to 1.
    Area { x: f64, y: f64, width: f64, height: f64 },
}

#[derive(Clone, Debug, PartialEq, Deserialize, ToSchema)]
#[schema(as = NewArtifactComment)]
pub struct NewComment {
    pub version: u32,
    pub place: Option<Place>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ArtifactSettings {
    /// Whether agents get the tools for artifacts. Without them, artifacts cost no tokens.
    pub tools: bool,
    /// The most that one version can have, from 1 to 1024.
    pub max_mb: u32,
    /// Names of hidden files and folders that agents may publish, such as `.well-known`. All others are refused.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// How other systems see the user.
    #[serde(default)]
    pub name: String,
}

/// The most that one version can have, unless the user chooses something else.
pub(crate) const DEFAULT_MAX_MB: u32 = 50;

/// A file that has arrived from the agent's machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceivedFile {
    /// In the workspace.
    pub path: String,
    pub hash: FileHash,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewVersion {
    /// Missing for a new artifact.
    pub artifact: Option<ArtifactId>,
    /// The version it continues. A must if there is an `artifact`.
    pub base: Option<u32>,
    /// Can be missing if there is an `artifact`. It then keeps what it has. So can `text` and `kind`.
    pub title: Option<String>,
    /// For whoever can't see it.
    pub text: Option<String>,
    pub kind: Option<String>,
    pub files: Vec<ReceivedFile>,
    /// What a page saves. Missing keeps what the artifact has.
    pub data: Option<BTreeMap<String, Collection>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub id: ArtifactId,
    pub number: u32,
    pub version: u32,
    /// False if the newest version was the same already.
    pub is_new: bool,
}

pub(crate) fn artifact_not_found() -> Error {
    Error::not_found("artifact_not_found", "There is no such artifact.")
}

pub(crate) fn version_not_found() -> Error {
    Error::not_found("version_not_found", "The artifact has no such version.")
}

pub(crate) fn invalid(text: impl Into<String>) -> Error {
    Error::invalid("invalid_artifact", text)
}

fn within(text: &str, most: usize, what: &str) -> Result<String> {
    let text = text.trim();
    let count = text.chars().count();
    if text.is_empty() || count > most {
        return Err(invalid(format!("Give {what} of 1 to {most} characters. This one has {count}.")));
    }
    Ok(text.into())
}

pub(crate) fn check_title(title: &str) -> Result<String> {
    let title = within(title, MAX_TITLE, "a title")?;
    if title.chars().any(char::is_control) { Err(invalid("A title is one line.")) } else { Ok(title) }
}

/// Another system may allow more, and a title is shown on one line.
pub(crate) fn clean_title(title: &str) -> String {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    title.chars().filter(|letter| !letter.is_control()).take(MAX_TITLE).collect()
}

pub(crate) fn check_comment(text: &str) -> Result<String> {
    within(text, MAX_COMMENT, "a comment")
}

pub(crate) fn check_text(text: &str) -> Result<String> {
    within(text, MAX_TEXT, "a `text` that says what it shows,")
}

impl NewComment {
    pub(crate) fn checked(self) -> Result<Self> {
        let place = match self.place {
            Some(Place::Quote { text }) => Some(Place::Quote { text: within(&text, MAX_QUOTE, "a quote")? }),
            Some(Place::Area { x, y, width, height }) => {
                let is_share = |part: &f64| (0.0..=1.0).contains(part);
                let ends = [x + width, y + height];
                if ![x, y, width, height].iter().chain(&ends).all(is_share) {
                    return Err(invalid("An area has to be inside of the picture, in shares from 0 to 1."));
                }
                self.place
            }
            None => None,
        };
        Ok(Self { version: self.version, place, text: check_comment(&self.text)? })
    }
}

impl ArtifactSettings {
    pub(crate) fn check(&self) -> Result<()> {
        let refused = |text| Err(Error::invalid("invalid_settings", text));
        if !(1..=MAX_MB).contains(&self.max_mb) {
            return refused(format!("Choose from 1 to {MAX_MB} MB."));
        }
        if self.name.chars().count() > MAX_NAME || self.name.chars().any(char::is_control) {
            return refused(format!("A name is one line of at most {MAX_NAME} characters."));
        }
        let is_name = |name: &String| {
            let rest = name.trim_start_matches('.');
            name.starts_with('.')
                && !rest.is_empty()
                && name.len() <= 255
                && !name.contains(['/', '\\', '\0'])
        };
        if self.hidden.len() > MAX_HIDDEN || !self.hidden.iter().all(is_name) {
            return refused(format!(
                "Name up to {MAX_HIDDEN} hidden files or folders, each with a dot at the start and without a path."
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_has_words_and_a_place_that_exists() {
        let comment = |text: &str, place| NewComment { version: 1, place, text: text.into() }.checked();
        assert_eq!(comment(" Too red ", None).unwrap().text, "Too red");
        assert!(comment(" ", None).is_err());
        assert!(comment(&"a".repeat(MAX_COMMENT + 1), None).is_err());
        let area = |x, width| Some(Place::Area { x, y: 0.0, width, height: 1.0 });
        assert!(comment("a", area(0.5, 0.5)).is_ok());
        for (x, width) in [(0.6, 0.5), (-0.1, 0.5), (f64::NAN, 0.1), (0.0, f64::INFINITY)] {
            assert!(comment("a", area(x, width)).is_err(), "{x} {width}");
        }
        assert!(comment("a", Some(Place::Quote { text: String::new() })).is_err());
    }

    #[test]
    fn a_title_is_one_short_line() {
        assert_eq!(check_title(" Sales ").unwrap(), "Sales");
        for wrong in ["", " ", "a\nb", "a\u{1b}[31m", &"a".repeat(MAX_TITLE + 1)] {
            assert!(check_title(wrong).is_err(), "{wrong:?}");
        }
        assert!(check_title(&"é".repeat(MAX_TITLE)).is_ok());
        assert_eq!(clean_title(" Sales\n\u{1b}[31m  2 "), "Sales [31m 2");
        assert_eq!(clean_title(&"é".repeat(MAX_TITLE + 1)).chars().count(), MAX_TITLE);
    }

    #[test]
    fn a_version_can_not_be_without_a_limit() {
        for (max_mb, fits) in [(0, false), (1, true), (1024, true), (1025, false)] {
            let settings = ArtifactSettings { tools: true, max_mb, hidden: vec![], name: String::new() };
            assert_eq!(settings.check().is_ok(), fits, "{max_mb}");
        }
    }

    #[test]
    fn only_hidden_names_can_be_allowed() {
        let fits = |hidden: Vec<String>| {
            ArtifactSettings { tools: true, max_mb: 1, hidden, name: String::new() }.check().is_ok()
        };
        assert!(fits(vec![".well-known".into(), ".env".into()]));
        for wrong in ["", ".", "..", "env", "a/.env", ".a/b"] {
            assert!(!fits(vec![wrong.into()]), "{wrong:?}");
        }
        assert!(!fits(vec![".a".into(); MAX_HIDDEN + 1]));
    }
}
