use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::By;

/// Why a server refused something. It never changes, so clients can act on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Invalid,
    NotSignedIn,
    /// Only for something that the one who asks may see.
    NotAllowed,
    /// Also for something that they may not see.
    NotFound,
    Conflict,
    /// Files have to be sent first. Which ones is in `sha256`.
    MissingFiles,
    /// For a deleted version, for a deleted artifact to whoever created or deleted it, and for changes that are too
    /// old.
    Gone,
    TooLarge,
    /// What is asked for starts behind the end of the file.
    InvalidRange,
    RateLimited,
    /// Trying again later can help.
    Internal,
}

const CODES: [(Code, u16, &str); 11] = [
    (Code::Invalid, 400, "invalid"),
    (Code::NotSignedIn, 401, "not_signed_in"),
    (Code::NotAllowed, 403, "not_allowed"),
    (Code::NotFound, 404, "not_found"),
    (Code::Conflict, 409, "conflict"),
    (Code::MissingFiles, 409, "missing_files"),
    (Code::Gone, 410, "gone"),
    (Code::TooLarge, 413, "too_large"),
    (Code::InvalidRange, 416, "invalid_range"),
    (Code::RateLimited, 429, "rate_limited"),
    (Code::Internal, 500, "internal"),
];

impl Code {
    fn known(self) -> (Self, u16, &'static str) {
        CODES.into_iter().find(|(code, ..)| *code == self).unwrap_or((self, 500, "internal"))
    }

    pub fn status(self) -> u16 {
        self.known().1
    }

    pub fn as_str(self) -> &'static str {
        self.known().2
    }

    /// What an answer means. The status counts if there is no code that is known here.
    pub fn read(status: u16, code: Option<&str>) -> Option<Self> {
        let named = CODES.into_iter().find(|(_, known, name)| *known == status && Some(*name) == code);
        named.or_else(|| CODES.into_iter().find(|(_, known, _)| *known == status)).map(|(code, ..)| code)
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An answer that isn't a success, in the form of RFC 9457.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Refusal {
    pub status: u16,
    /// Text, because a newer server can have others.
    pub code: String,
    /// For people.
    #[serde(default)]
    pub detail: String,
    /// Files that have to be sent, if there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sha256: Vec<String>,
    /// With `conflict` after a push: the ID of the current version, to read it and try again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// Who published the current version.
    #[serde(default, rename = "updatedBy", skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<Box<By>>,
    #[serde(flatten)]
    #[schema(ignore)]
    pub more: BTreeMap<String, serde_json::Value>,
}

impl Refusal {
    pub const MEDIA_TYPE: &'static str = "application/problem+json";

    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            status: code.status(),
            code: code.as_str().into(),
            detail: detail.into(),
            sha256: Vec::new(),
            current: None,
            updated_by: None,
            more: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_its_status_and_name() {
        for (code, status, name) in CODES {
            assert_eq!((code.status(), code.as_str()), (status, name));
            assert_eq!(Code::read(status, Some(name)), Some(code));
            assert_eq!(serde_json::to_value(code).unwrap(), name);
        }
        assert_eq!(Code::read(409, Some("new_one")), Some(Code::Conflict));
        assert_eq!(Code::read(404, Some("conflict")), Some(Code::NotFound));
        assert_eq!(Code::read(500, None), Some(Code::Internal));
        assert_eq!(Code::read(502, None), None);
    }

    #[test]
    fn a_refusal_names_the_missing_files() {
        let mut refusal = Refusal::new(Code::MissingFiles, "Send them first.");
        assert!(!serde_json::to_string(&refusal).unwrap().contains("sha256"));
        refusal.sha256.push("a".repeat(64));
        refusal.current = Some("b".repeat(64));
        refusal.updated_by = Some(Box::default());
        let text = serde_json::to_string(&refusal).unwrap();
        assert!(text.contains("updatedBy"));
        assert_eq!(serde_json::from_str::<Refusal>(&text).unwrap(), refusal);
    }
}
