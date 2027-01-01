use huxflux_kernel::{Error, MachineId, Result, public_site};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;

/// A site where an agent may act as the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AllowedSite {
    /// Such as `https://example.com`. Others with the same ending are not included.
    pub site: String,
    /// Only in the Chrome on this computer.
    pub machine: MachineId,
    pub allowed_at_ms: i64,
}

/// What the agent's machine needs to know right before each command in the browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Permit {
    /// Of the agent, which the user sees in Chrome.
    pub name: String,
    pub sites: Vec<String>,
}

/// Exactly the address of a site, because that is what the user reads and what the browser compares.
pub(crate) fn checked(site: &str) -> Result<()> {
    let found = site.parse::<Url>().ok().as_ref().and_then(public_site);
    if found.as_deref() == Some(site) {
        return Ok(());
    }
    Err(Error::invalid("site_refused", "This is no site on the internet, such as `https://example.com`."))
}

pub(crate) fn summary(site: &str) -> String {
    format!(
        "Use {site} in your Chrome. There, this agent can see and do everything that you can, in your name, until you \
         take it back."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_site_on_the_internet_can_be_asked_for() {
        for site in ["https://example.com", "http://example.com:8080", "https://xn--e1awd7f.com"] {
            assert!(checked(site).is_ok(), "{site}");
        }
        for other in [
            "https://example.com/",
            "https://example.com/a",
            "https://user@example.com",
            "https://EXAMPLE.com",
            "https://еxample.com",
            "https://example.com\nand more",
            "example.com",
            "http://localhost:3000",
            "http://192.168.0.1",
            "https://router",
            "chrome://settings",
            "file:///etc/passwd",
            "",
        ] {
            assert_eq!(checked(other).unwrap_err().code(), "site_refused", "{other}");
        }
    }

    #[test]
    fn the_user_reads_what_it_means() {
        assert!(summary("https://a.dev").contains("https://a.dev"));
        assert!(summary("https://a.dev").contains("in your name"));
    }
}
