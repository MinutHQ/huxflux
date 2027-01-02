//! What a plugin says about the code host that it adds, and where that is.

use std::{
    fmt::{self, Display, Formatter},
    str::FromStr,
};

use huxflux_kernel::{Error, Result, is_protected};
use huxflux_protocol::Host;
use serde::{Deserialize, Serialize};
use url::Url;

/// How many pull requests one request may ask for.
const MOST_AT_ONCE: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools, reason = "each one is a line in the manifest")]
pub struct CodeHostEntry {
    /// The plugin may always reach it, so its permissions don't repeat it.
    pub address: HostAddress,
    /// Others run it too, and the user can say where theirs is.
    #[serde(default)]
    pub self_hosted: bool,
    pub name: String,
    /// The host's own word, such as "merge request".
    pub pull: String,
    /// The page of a pull request below the address, such as `/{repository}/-/merge_requests/{number}`.
    pub pull_path: String,
    #[serde(default)]
    pub can_open: bool,
    #[serde(default)]
    pub has_drafts: bool,
    #[serde(default)]
    pub can_set_draft: bool,
    #[serde(default)]
    pub can_ask_reviewers: bool,
    #[serde(default)]
    pub can_merge: bool,
    /// It knows everything that a repository requires, and whether this user may merge without it.
    #[serde(default)]
    pub can_skip_requirements: bool,
    #[serde(default)]
    pub can_delete_line: bool,
    /// How many pull requests `code_host/details` may ask for. Fewer if each one takes requests of its own.
    #[serde(default = "most_at_once")]
    pub details_at_once: usize,
}

const fn most_at_once() -> usize {
    MOST_AT_ONCE
}

impl CodeHostEntry {
    pub(crate) fn check(&self) -> Result<()> {
        let place = |part| self.pull_path.find(part);
        let has_both =
            place("{repository}").is_some_and(|at| place("{number}").is_some_and(|other| at < other));
        if self.name.is_empty() || self.pull.is_empty() || !has_both {
            let text = "[code_host] needs a name, its word for a pull request, and the path of its page with \
                        {repository} and then {number}.";
            return Err(Error::invalid("invalid_plugin", text));
        }
        if !(1..=MOST_AT_ONCE).contains(&self.details_at_once) {
            let text = format!("details_at_once must be from 1 to {MOST_AT_ONCE}.");
            return Err(Error::invalid("invalid_plugin", text));
        }
        Ok(())
    }
}

/// Where a code host is, such as `https://code.example.com`, with a port and a path if it has them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HostAddress {
    url: Url,
    host: Host,
}

impl HostAddress {
    /// The code host's ID, such as `code.example.com` or `code.example.com:8443`.
    pub fn id(&self) -> String {
        let port = self.url.port().map(|port| format!(":{port}")).unwrap_or_default();
        format!("{}{port}", self.name())
    }

    pub fn name(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    /// The place on the network.
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The path of a page of this host, without the part that all of its pages share.
    pub fn path_of<'a>(&self, page: &'a Url) -> Option<&'a str> {
        let is_web = matches!(page.scheme(), "http" | "https");
        // The usual ports count as the same, because many hosts answer on both.
        let is_here = is_web && page.host_str() == self.url.host_str() && page.port() == self.url.port();
        let path = page.path().strip_prefix(self.shared_path()).filter(|_| is_here)?;
        path.starts_with('/').then_some(path)
    }

    fn shared_path(&self) -> &str {
        self.url.path().trim_end_matches('/')
    }
}

impl FromStr for HostAddress {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let wrong = || {
            let text =
                format!("\"{text}\" is not the address of a code host, such as https://code.example.com.");
            Error::invalid("invalid_address", text)
        };
        let mut url = Url::parse(text.trim()).map_err(|_| wrong())?;
        let is_word = |one: char| one.is_ascii_alphanumeric() || matches!(one, '-' | '_' | '.' | '/');
        let is_plain = url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().chars().all(is_word)
            && !url.path().contains("//");
        if !is_protected(&url) || !is_plain {
            return Err(wrong());
        }
        let name = url.host_str().ok_or_else(wrong)?;
        let host: Host = match url.port() {
            Some(port) => format!("{name}:{port}").parse()?,
            None => name.parse()?,
        };
        if host.is_pattern() {
            return Err(wrong());
        }
        let shared = url.path().trim_end_matches('/').to_owned();
        url.set_path(&shared);
        Ok(Self { url, host })
    }
}

impl Display for HostAddress {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.url.as_str().trim_end_matches('/'))
    }
}

impl TryFrom<String> for HostAddress {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<HostAddress> for String {
    fn from(address: HostAddress) -> Self {
        address.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> HostAddress {
        text.parse().unwrap()
    }

    #[test]
    fn an_address_is_kept_as_it_is_meant() {
        for (text, kept, id, host) in [
            ("https://Code.Example.com/", "https://code.example.com", "code.example.com", "code.example.com"),
            ("https://a.b:443/x/", "https://a.b/x", "a.b", "a.b"),
            ("https://10.0.0.5:8080", "https://10.0.0.5:8080", "10.0.0.5:8080", "10.0.0.5:8080"),
            ("http://localhost:80/", "http://localhost", "localhost", "localhost"),
            ("https://[::1]:9", "https://[::1]:9", "[::1]:9", "[::1]:9"),
        ] {
            let address = address(text);
            let found = (address.to_string(), address.id(), address.host().to_string());
            assert_eq!(found, (kept.into(), id.into(), host.into()));
        }
    }

    #[test]
    fn nothing_hides_in_an_address() {
        for text in [
            "code.example.com",
            "ftp://code.example.com",
            "http://code.example.com",
            "http://10.0.0.5",
            "https://me:secret@code.example.com",
            "https://code.example.com/?a=b",
            "https://code.example.com/#a",
            "https://code.example.com/a%2Fb",
            "https://code.example.com//a",
            "https://*.example.com",
            "",
        ] {
            assert!(text.parse::<HostAddress>().is_err(), "{text}");
        }
    }

    #[test]
    fn only_its_own_pages_have_a_path() {
        let code = address("https://code.example.com:8443/git");
        let path = |page: &str| code.path_of(&Url::parse(page).unwrap()).map(ToOwned::to_owned);
        assert_eq!(path("https://code.example.com:8443/git/me/app").as_deref(), Some("/me/app"));
        for other in [
            "https://code.example.com/git/me/app",
            "https://code.example.com:8443/github/me/app",
            "https://code.example.com:8443/me/app",
            "https://example.com:8443/git/me/app",
            "ssh://code.example.com:8443/git/me/app",
        ] {
            assert_eq!(path(other), None, "{other}");
        }
        let plain = address("https://code.example.com");
        let page = Url::parse("http://code.example.com/me/app").unwrap();
        assert_eq!(plain.path_of(&page), Some("/me/app"));
    }
}
