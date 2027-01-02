//! Repositories, and the list of pull requests that changed.

use huxflux_pulls::{PullState, Summary};
use jiff::Timestamp;
use serde::Deserialize;

pub(crate) const PAGE: usize = 50;

/// What was known after an answer. As text: the time, a space and the version of the first page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) newest_ms: i64,
    pub(crate) version: Option<String>,
}

impl Cursor {
    /// An unreadable one is as good as none.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (newest, version) = text.split_once(' ')?;
        let version = Some(version.to_owned()).filter(|version| !version.is_empty());
        Some(Self { newest_ms: newest.parse().ok()?, version })
    }

    pub(crate) fn text(&self) -> String {
        format!("{} {}", self.newest_ms, self.version.as_deref().unwrap_or_default())
    }
}

pub(crate) fn path(repository: &str, page: usize) -> String {
    format!("repos/{repository}/pulls?state=all&sort=updated&direction=desc&per_page={PAGE}&page={page}")
}

#[derive(Deserialize)]
pub(crate) struct Repository {
    pub(crate) full_name: String,
    pub(crate) default_branch: String,
    #[serde(default)]
    pub(crate) parent: Option<Named>,
}

#[derive(Deserialize)]
pub(crate) struct Named {
    pub(crate) full_name: String,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    line: String,
    sha: String,
    repo: Option<Named>,
}

#[derive(Deserialize)]
struct Base {
    #[serde(rename = "ref")]
    line: String,
}

#[derive(Deserialize)]
pub(crate) struct Listed {
    number: u64,
    html_url: String,
    title: String,
    state: String,
    #[serde(default)]
    draft: bool,
    user: Option<User>,
    head: Head,
    base: Base,
    created_at: Timestamp,
    updated_at: Timestamp,
    closed_at: Option<Timestamp>,
    merged_at: Option<Timestamp>,
}

impl From<Listed> for Summary {
    fn from(one: Listed) -> Self {
        let state = match (one.merged_at, one.state.as_str(), one.draft) {
            (Some(_), ..) => PullState::Merged,
            (None, "closed", _) => PullState::Closed,
            (None, _, true) => PullState::Draft,
            (None, _, false) => PullState::Open,
        };
        Self {
            number: one.number,
            url: one.html_url,
            title: one.title,
            state,
            author: one.user.map_or_else(|| NOBODY.into(), |user| user.login),
            from: one.head.repo.map(|repo| repo.full_name.to_ascii_lowercase()),
            line: one.head.line,
            commit: one.head.sha,
            base: one.base.line,
            created_at_ms: one.created_at.as_millisecond(),
            updated_at_ms: one.updated_at.as_millisecond(),
            closed_at_ms: one.closed_at.map(Timestamp::as_millisecond),
            lines: None,
        }
    }
}

/// How GitHub shows an account that was deleted.
pub(crate) const NOBODY: &str = "ghost";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_survives_being_saved() {
        for version in [None, Some("W/\"a b\"".to_owned())] {
            let cursor = Cursor { newest_ms: 5, version };
            assert_eq!(Cursor::parse(&cursor.text()), Some(cursor));
        }
        assert_eq!(Cursor::parse("something else"), None);
    }
}
