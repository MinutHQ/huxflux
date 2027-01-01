//! What is sent over the API of version 1.

use std::{collections::BTreeMap, fmt, ops::Not};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::Access;

pub const VERSION: u32 = 1;
/// Where a server describes itself.
pub const WELL_KNOWN: &str = "/.well-known/common-artifacts";

/// What a server says about itself to anyone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Description {
    /// Of the protocol.
    pub versions: Vec<u32>,
    pub name: String,
    /// An address with the origin of the server, or only a path.
    pub api: String,
    /// Names that aren't in this document have a domain in reverse.
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub auth: Vec<String>,
    #[serde(default)]
    pub limits: Limits,
}

impl Description {
    pub const PUSH: &'static str = "push";
    pub const COMMENTS: &'static str = "comments";
    pub const DATA: &'static str = "data";
    pub const PUBLIC: &'static str = "public";

    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|known| known == feature)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    pub file_bytes: u64,
    pub version_bytes: u64,
    pub files: u32,
    pub manifest_bytes: u64,
    pub record_bytes: u64,
    /// In one artifact.
    pub records: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: 50 << 20,
            version_bytes: 50 << 20,
            files: 500,
            manifest_bytes: 1 << 20,
            record_bytes: 1 << 16,
            records: 10_000,
        }
    }
}

/// The person that a client acts for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Me {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub can_push: bool,
}

/// A part of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Missing on the last page. Send it back as `cursor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Only on the first page of records: where to start with `changes`, so that nothing falls in between.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactInfo {
    pub id: String,
    /// Missing if it isn't for whoever asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    pub title: String,
    pub kind: String,
    /// The ID of the newest version.
    pub current: String,
    pub updated_at: String,
    pub access: Access,
    /// Who published the current version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<By>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Person>,
    /// The ID in `by` of the person that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub me: Option<String>,
    /// Where people open it on its own server, if it has a page for that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(flatten)]
    #[schema(ignore)]
    pub more: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub id: String,
    #[serde(default)]
    pub based_on: Option<String>,
    /// Who published it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<By>,
    pub created_at: String,
    /// It is `gone`, and only its place in the history is left.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub deleted: bool,
}

/// Hashes to ask about, and those of them that have to be sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Missing {
    pub sha256: Vec<String>,
    /// Where to send some of them instead, by hash.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uploads: BTreeMap<String, Upload>,
}

/// Send the file here with `PUT` and these headers, and without the token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = CommonUpload)]
pub struct Upload {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct NewArtifact {
    pub space: String,
    /// The exact bytes, as text.
    pub manifest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewVersion {
    #[serde(default)]
    pub based_on: Option<String>,
    pub manifest: String,
}

/// Who did something. Set by the home, never by a client or page. If both are there, always show both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct By {
    /// Who did it, or for whom the agent did it. Missing for an agent that works for nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Person>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Person {
    /// Another one in each artifact, so that nobody can be followed from one to the next.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = CommonAgent)]
pub struct Agent {
    /// Only for agents that the home knows itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// The name of the system it belongs to, if that isn't the home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
}

/// "Report agent, on behalf of Ada".
impl fmt::Display for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.agent, &self.person) {
            (Some(agent), Some(person)) => write!(f, "{}, on behalf of {}", agent.name, person.name),
            (Some(agent), None) => f.write_str(&agent.name),
            (None, Some(person)) => f.write_str(&person.name),
            (None, None) => f.write_str("Someone"),
        }
    }
}

/// What a comment is about. Everything in an area is a share of the width or height, from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
#[schema(as = CommonPlace)]
pub enum Place {
    /// Words in the artifact.
    Quote {
        text: String,
    },
    Area {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommentInfo {
    pub id: String,
    /// The ID of the version that was open.
    pub version: String,
    pub text: String,
    /// Any JSON, because a newer server can have others than `Place`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Value>,
    pub by: By,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<String>,
    #[serde(default)]
    pub resolved: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = CommonNewComment)]
pub struct NewComment {
    pub version: String,
    pub text: String,
    #[serde(default)]
    pub place: Option<Place>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CommentChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<bool>,
}

/// What someone entered in a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub value: Value,
    pub by: By,
    /// Who changed it last, if it isn't as it was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<By>,
    /// Goes up with each change.
    pub rev: u64,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct NewRecord {
    pub value: Value,
}

/// What happened in a collection since `after`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RecordChanges {
    /// As they are now, also new ones.
    pub changed: Vec<Record>,
    /// Their IDs.
    pub removed: Vec<String>,
    pub after: String,
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};

    use super::*;
    use crate::{Right, VisibleTo};

    #[test]
    fn what_a_newer_server_adds_is_no_error() {
        let read: Description = from_value(json!({
            "versions": [1, 2], "name": "Acme", "api": "/v1", "features": ["push", "com.acme.reviews"],
            "limits": { "files": 5, "colours": 3 }, "later": {},
        }))
        .unwrap();
        assert!(read.has(Description::PUSH) && !read.has(Description::DATA));
        assert_eq!((read.limits.files, read.limits.records), (5, 10_000));
        let artifact: ArtifactInfo = from_value(json!({
            "id": "art_71", "title": "Sales", "kind": "html", "current": "5b", "updatedAt": "2027-01-04T09:30:00Z",
            "access": { "can": ["read"], "visibleTo": "shared" }, "colour": "red",
        }))
        .unwrap();
        assert_eq!((artifact.access.visible_to, artifact.url), (VisibleTo::Shared, None));
        assert!(artifact.access.can.has(Right::Read) && artifact.access.agents.is_empty());
        assert_eq!(artifact.more["colour"], "red");
    }

    #[test]
    fn an_agent_is_never_shown_as_its_person() {
        let person = Some(Person { id: "p_1".into(), name: "Ada".into(), avatar: None });
        let agent = Some(Agent { name: "Report agent".into(), ..Agent::default() });
        for (by, shown) in [
            (By { person: person.clone(), agent: None }, "Ada"),
            (By { person, agent: agent.clone() }, "Report agent, on behalf of Ada"),
            (By { person: None, agent }, "Report agent"),
        ] {
            assert_eq!(by.to_string(), shown);
        }
    }

    #[test]
    fn a_page_of_a_list_has_only_what_it_needs() {
        let last = Page::<String> { items: vec![], next: None, after: None };
        assert_eq!(serde_json::to_value(last).unwrap(), json!({ "items": [] }));
    }
}
