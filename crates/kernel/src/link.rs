//! Links to tickets and other pages. Read from the address alone, so nothing is ever asked.

use serde::Serialize;
use url::Url;
use utoipa::ToSchema;

use crate::{Error, Result};

const LONGEST: usize = 2000;
/// Parts of an address that a ticket's number comes after.
const NUMBERED: [&str; 5] = ["issues", "pull", "pulls", "merge_requests", "pull-requests"];

/// Where it leads, so that apps can choose an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Linear,
    Jira,
    Github,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Link {
    pub url: String,
    pub kind: LinkKind,
    /// Of the ticket, such as `ABC-123` or `#45`. Missing if it doesn't look like a link to one.
    pub id: Option<String>,
}

impl Link {
    /// For an address that was checked before.
    pub fn to(url: impl Into<String>) -> Self {
        let url = url.into();
        let id = ticket_id(&url);
        Self { kind: kind(&url, id.is_some()), id, url }
    }

    /// Only addresses that an app can open safely.
    pub fn check(url: &str) -> Result<Self> {
        let wrong =
            || Error::invalid("invalid_link", "Give the whole address, such as https://example.com/1.");
        let known = Url::parse(url.trim()).map_err(|_| wrong())?;
        let is_page = matches!(known.scheme(), "http" | "https") && known.host_str().is_some();
        let has_login = !known.username().is_empty() || known.password().is_some();
        if !is_page || has_login || known.as_str().len() > LONGEST {
            return Err(wrong());
        }
        Ok(Self::to(known))
    }

    /// The one that was given, or the first one to a ticket in the text. An empty one means none.
    pub fn given_or_in(given: Option<&str>, text: &str) -> Result<Option<Self>> {
        match given {
            Some(given) if given.trim().is_empty() => Ok(None),
            Some(given) => Self::check(given).map(Some),
            None => Ok(text.split_whitespace().filter_map(address_in).find_map(|url| {
                let link = Self::check(url).ok()?;
                link.id.is_some().then_some(link)
            })),
        }
    }
}

/// The address in a word such as `<https://…>,` or `[Login](https://…)`.
pub fn address_in(word: &str) -> Option<&str> {
    let start = word.find("https://").or_else(|| word.find("http://"))?;
    let address = word.get(start..)?.split(['>', ')', ']', '"', '\'', '`']).next()?;
    Some(address.trim_end_matches(['.', ',']))
}

/// What people call the ticket at this address.
pub fn ticket_id(url: &str) -> Option<String> {
    let address = url.split_once("://").map_or(url, |(_, rest)| rest);
    let mut last = "";
    for part in address.split(['/', '?', '&', '=', '#']).skip(1) {
        let is_number = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        if is_number && NUMBERED.contains(&last) {
            return Some(format!("#{part}"));
        }
        if is_ticket_key(part) {
            return Some(part.to_owned());
        }
        last = part;
    }
    None
}

/// As issue trackers write it, such as `ABC-123`.
pub fn is_ticket_key(word: &str) -> bool {
    word.split_once('-').is_some_and(|(team, number)| {
        (2..=10).contains(&team.len())
            && team.starts_with(|c: char| c.is_ascii_uppercase())
            && team.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && (1..=6).contains(&number.len())
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

fn kind(url: &str, has_id: bool) -> LinkKind {
    let Ok(url) = Url::parse(url) else { return LinkKind::Other };
    let host = url.host_str().unwrap_or_default();
    // Jira can also run on a company's own site, and shares its usual one with a wiki.
    let is_jira = has_id && (host.ends_with(".atlassian.net") || url.path().contains("/browse/"));
    match host {
        "linear.app" => LinkKind::Linear,
        "github.com" | "www.github.com" => LinkKind::Github,
        _ if is_jira => LinkKind::Jira,
        _ => LinkKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_and_the_id_come_from_the_address() {
        for (url, kind, id) in [
            ("https://linear.app/acme/issue/ABC-123/fix-the-login", LinkKind::Linear, Some("ABC-123")),
            ("https://acme.atlassian.net/browse/WEB-7", LinkKind::Jira, Some("WEB-7")),
            ("https://acme.atlassian.net/jira/board?selectedIssue=WEB-7", LinkKind::Jira, Some("WEB-7")),
            ("https://tickets.acme.example/browse/WEB-7", LinkKind::Jira, Some("WEB-7")),
            ("https://github.com/acme/app/issues/45", LinkKind::Github, Some("#45")),
            ("https://github.com/acme/app/pull/45/files", LinkKind::Github, Some("#45")),
            ("https://code.acme.example/app/-/merge_requests/3", LinkKind::Other, Some("#3")),
            // Another site can't pass itself off as one of them.
            ("https://linear.app.example/issue/ABC-1", LinkKind::Other, Some("ABC-1")),
            ("https://example.com/github.com/issues/5", LinkKind::Other, Some("#5")),
            ("https://github.com/acme/app", LinkKind::Github, None),
            ("https://acme.atlassian.net/wiki/spaces/A", LinkKind::Other, None),
            ("https://example.com/", LinkKind::Other, None),
        ] {
            let link = Link::check(url).unwrap();
            assert_eq!((link.kind, link.id.as_deref(), link.url.as_str()), (kind, id, url));
        }
    }

    #[test]
    fn an_app_can_open_every_link() {
        let long = format!("https://example.com/{}", "a".repeat(LONGEST));
        for wrong in [
            "ABC-123",
            "javascript:alert(1)//browse/ABC-1",
            "file:///etc/passwd",
            "https://me:secret@example.com/browse/ABC-1",
            "https://token@example.com/browse/ABC-1",
            &long,
        ] {
            assert_eq!(Link::check(wrong).unwrap_err().code(), "invalid_link", "{wrong}");
        }
    }

    #[test]
    fn a_text_gives_the_first_link_to_a_ticket() {
        let found = |given, text| Link::given_or_in(given, text).unwrap().map(|link| link.url);
        let text = "See https://example.com and [it](https://linear.app/a/issue/AB-1/x), <https://a.example/browse/AB-2>.";
        assert_eq!(found(None, text).unwrap(), "https://linear.app/a/issue/AB-1/x");
        assert_eq!(found(Some(" https://example.com/ "), text).unwrap(), "https://example.com/");
        assert_eq!(found(Some(""), text), None, "the user wants none");
        assert_eq!(found(None, "Fix AB-1, see https://example.com"), None);
        assert!(Link::given_or_in(Some("AB-1"), "").is_err());
    }
}
