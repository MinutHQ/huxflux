//! The web addresses of hubs. Each name comes from the hub's own secret, so nobody else can get it, and nothing is saved.

use std::str::FromStr;

use anyhow::{Context, ensure};
use huxflux_kernel::hash_secret;

/// Enough that nobody finds another secret with the same name.
const LENGTH: usize = 32;
const HTTPS: u16 = 443;

/// The domain below which hubs get their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    domain: String,
    port: u16,
}

impl Names {
    /// `hub` is the hub's address here. It can't be found out from the name, which everybody can see.
    pub(crate) fn name_of(hub: &str) -> String {
        hash_secret(&format!("web address {hub}")).chars().take(LENGTH).collect()
    }

    pub(crate) fn address_of(&self, hub: &str) -> String {
        let (name, domain) = (Self::name_of(hub), &self.domain);
        if self.port == HTTPS {
            format!("https://{name}.{domain}")
        } else {
            format!("https://{name}.{domain}:{}", self.port)
        }
    }

    /// The hub's part of a server name. `None` if it is not below our domain.
    pub(crate) fn find(&self, server_name: &str) -> Option<String> {
        let name = server_name.trim_end_matches('.').to_ascii_lowercase();
        let own = name.strip_suffix(&self.domain)?.strip_suffix('.')?;
        Some(own.to_owned())
    }
}

impl FromStr for Names {
    type Err = anyhow::Error;

    /// Such as `hubs.example.com`. With a port only if clients come to another one than 443.
    fn from_str(text: &str) -> anyhow::Result<Self> {
        let text = text.trim().to_ascii_lowercase();
        let (domain, port) = match text.split_once(':') {
            Some((domain, port)) => (domain, port.parse().context("the port of the domain for hubs")?),
            None => (text.as_str(), HTTPS),
        };
        let is_part = |part: &str| {
            !part.is_empty()
                && part.len() <= 63
                && part.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-')
                && !part.starts_with('-')
                && !part.ends_with('-')
        };
        let is_domain = domain.split('.').count() > 1 && domain.split('.').all(is_part) && domain.len() < 200;
        ensure!(is_domain, "`{text}` is not a domain such as `hubs.example.com`");
        Ok(Self { domain: domain.to_owned(), port })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_nothing_about_the_hub_and_is_found_only_below_the_domain() {
        let names: Names = "Hubs.Example.com".parse().unwrap();
        let hub = hash_secret("a token");
        let name = Names::name_of(&hub);
        assert_eq!(name.len(), LENGTH);
        assert!(!hub.contains(&name) && name != Names::name_of(&hash_secret("another token")));
        assert_eq!(names.address_of(&hub), format!("https://{name}.hubs.example.com"));
        let with_port: Names = "hubs.example.com:8443".parse().unwrap();
        assert_eq!(with_port.address_of(&hub), format!("https://{name}.hubs.example.com:8443"));
        for (server_name, expected) in [
            ("one.hubs.example.com", Some("one")),
            ("ONE.Hubs.Example.COM.", Some("one")),
            ("two.one.hubs.example.com", Some("two.one")),
            ("hubs.example.com", None),
            ("onehubs.example.com", None),
            ("one.hubs.example.com.evil.example", None),
            ("relay.example.com", None),
        ] {
            assert_eq!(names.find(server_name).as_deref(), expected, "{server_name}");
        }
    }

    #[test]
    fn a_wrong_domain_is_refused() {
        for wrong in
            ["", "hubs", "*.example.com", "https://example.com", "a b.com", "example.com:x", "-a.com"]
        {
            assert!(wrong.parse::<Names>().is_err(), "{wrong}");
        }
    }
}
