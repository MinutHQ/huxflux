//! A place in the network that an agent may reach, as the user writes it.

use std::{
    fmt::{self, Display, Formatter},
    net::IpAddr,
    str::FromStr,
};

use huxflux_kernel::{Error, Result};
use serde::{Deserialize, Serialize};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{ObjectBuilder, RefOr, Schema, schema::Type},
};

const WEB: [u16; 2] = [443, 80];
const LONGEST: usize = 253;

/// Such as `example.com`, `*.example.com` for everything below it, or `localhost:5432`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Host {
    name: String,
    port: Option<u16>,
}

/// As it is compared: `Example.COM.` and `example.com` are the same place.
pub fn plain_name(name: &str) -> String {
    let name = name.strip_suffix('.').unwrap_or(name).trim_start_matches('[').trim_end_matches(']');
    name.to_ascii_lowercase()
}

impl Host {
    /// Without a port, only the two of the web are meant.
    pub fn allows(&self, name: &str, port: u16) -> bool {
        let name = plain_name(name);
        let has_name = match self.name.strip_prefix("*.") {
            Some(parent) => name.strip_suffix(parent).is_some_and(|start| start.ends_with('.')),
            None => name == self.name,
        };
        has_name && self.port.map_or(WEB.contains(&port), |own| own == port)
    }

    /// Whether everything that this allows is also allowed by `other`.
    pub fn is_within(&self, other: &Self) -> bool {
        let has_name = self.name == other.name
            || other.name.strip_prefix('*').is_some_and(|parent| self.name.ends_with(parent));
        has_name && (self.port == other.port || other.port.is_none() && self.port.is_some_and(is_web))
    }

    /// The user means a place in their own network. Any other name may not lead there.
    pub fn is_local(&self) -> bool {
        let ends_local = [".local", ".internal", ".lan"].iter().any(|end| self.name.ends_with(end));
        self.name.parse::<IpAddr>().is_ok() || !self.name.contains('.') || ends_local
    }

    pub fn is_pattern(&self) -> bool {
        self.name.starts_with('*')
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Missing for the two of the web.
    pub fn port(&self) -> Option<u16> {
        self.port
    }
}

fn is_web(port: u16) -> bool {
    WEB.contains(&port)
}

impl FromStr for Host {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let wrong = |why: &str| Error::invalid("invalid_host", format!("\"{text}\" {why}"));
        if let Ok(address) = text.trim_matches(['[', ']']).parse::<IpAddr>() {
            return Ok(Self { name: address.to_string(), port: None });
        }
        let (name, port) = match text.rsplit_once(':') {
            Some((name, port)) => {
                let port = port.parse().ok().filter(|port| *port != 0);
                (name, Some(port.ok_or_else(|| wrong("has no valid port."))?))
            }
            None => (text, None),
        };
        let name = plain_name(name);
        if name.parse::<IpAddr>().is_ok() {
            return Ok(Self { name, port });
        }
        let rest = name.strip_prefix("*.").unwrap_or(&name);
        let is_label = |label: &str| {
            let is_known = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            !label.is_empty() && label.len() < 64 && label.chars().all(is_known)
        };
        if name.len() > LONGEST || !rest.split('.').all(is_label) {
            return Err(wrong("is not the name of a host. Write only the name, such as example.com."));
        }
        // A number at the end is an address in one of its unusual forms, such as 127.1.
        if rest.rsplit('.').next().is_some_and(|end| end.starts_with(|c: char| c.is_ascii_digit())) {
            return Err(wrong("is not a name or a complete address."));
        }
        if name != rest && !rest.contains('.') {
            return Err(wrong("would allow far too much."));
        }
        Ok(Self { name, port })
    }
}

impl Display for Host {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.port {
            Some(port) if self.name.contains(':') => write!(f, "[{}]:{port}", self.name),
            Some(port) => write!(f, "{}:{port}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

impl TryFrom<String> for Host {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<Host> for String {
    fn from(host: Host) -> Self {
        host.to_string()
    }
}

impl PartialSchema for Host {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new().schema_type(Type::String).examples(["*.example.com"]).into()
    }
}

impl ToSchema for Host {}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> Host {
        text.parse().unwrap()
    }

    #[test]
    fn a_host_allows_exactly_what_it_says() {
        for (rule, name, port, expected) in [
            ("example.com", "example.com", 443, true),
            ("example.com", "EXAMPLE.com.", 80, true),
            ("example.com", "example.com", 22, false),
            ("example.com", "api.example.com", 443, false),
            ("example.com", "badexample.com", 443, false),
            ("example.com", "example.com.evil.net", 443, false),
            ("*.example.com", "api.example.com", 443, true),
            ("*.example.com", "a.b.example.com", 443, true),
            ("*.example.com", "example.com", 443, false),
            ("*.example.com", "badexample.com", 443, false),
            ("localhost:5432", "localhost", 5432, true),
            ("localhost:5432", "localhost", 443, false),
            ("192.168.1.2:8080", "192.168.1.2", 8080, true),
            ("[::1]:8080", "[::1]", 8080, true),
        ] {
            assert_eq!(host(rule).allows(name, port), expected, "{rule} {name}:{port}");
        }
    }

    #[test]
    fn a_smaller_place_is_within_a_larger_one() {
        for (one, other, expected) in [
            ("a.example.com", "*.example.com", true),
            ("*.a.example.com", "*.example.com", true),
            ("*.example.com", "a.example.com", false),
            ("example.com", "*.example.com", false),
            ("badexample.com", "*.example.com", false),
            ("example.com:443", "example.com", true),
            ("example.com:22", "example.com", false),
            ("example.com", "example.com:443", false),
        ] {
            assert_eq!(host(one).is_within(&host(other)), expected, "{one} in {other}");
        }
    }

    #[test]
    fn mistakes_and_far_too_wide_ones_are_refused() {
        let bad = ["", "*", "*.com", "https://example.com", "a b", "example.com:0", "example.com:x", "a..b"];
        for text in bad.into_iter().chain(["127.1", "0x7f.1", "2130706433", "ex*mple.com", "me@example.com"])
        {
            assert_eq!(text.parse::<Host>().unwrap_err().code(), "invalid_host", "{text}");
        }
    }

    #[test]
    fn it_is_written_as_it_is_read() {
        for text in ["example.com", "*.example.com:8443", "[::1]:80", "10.0.0.1:1"] {
            assert_eq!(host(text).to_string(), text);
        }
        assert!(["localhost:1", "nas.local", "10.0.0.1"].iter().all(|text| host(text).is_local()));
        assert!(!host("example.com").is_local());
    }
}
