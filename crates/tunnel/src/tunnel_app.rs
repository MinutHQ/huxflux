//! What an app needs to reach its hub from anywhere.

use std::{fmt, str::FromStr};

use huxflux_kernel::{Error, Result, is_protected};
use reqwest::Client;
use url::Url;

use crate::{
    tunnel_identity::{Identity, PublicKey},
    tunnel_secure::{Secured, connect},
    tunnel_socket::{Bytes, bytes, dial},
};

/// What a QR code contains. Whoever sees it within ten minutes can add an app, but only once.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    pub relay: Url,
    /// The hub's address at the relay.
    pub hub: String,
    /// Makes sure that it is this hub and not the relay that answers.
    pub key: PublicKey,
    pub code: String,
}

const START: &str = "huxflux://pair";

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = url::form_urlencoded::Serializer::new(String::new());
        fields.append_pair("relay", self.relay.as_str()).append_pair("hub", &self.hub);
        fields.append_pair("key", &self.key.to_string()).append_pair("code", &self.code);
        write!(f, "{START}?{}", fields.finish())
    }
}

/// Without the code, so it can't reach a log.
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Link({}, {})", self.relay, self.hub)
    }
}

impl FromStr for Link {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let invalid = || Error::invalid("invalid_link", "This is not a pairing link.");
        let fields = text.trim().strip_prefix(START).and_then(|rest| rest.strip_prefix('?'));
        let fields = fields.ok_or_else(invalid)?.as_bytes();
        let field = |name: &str| {
            let mut found = url::form_urlencoded::parse(fields).filter(|(key, _)| key == name);
            // Two of the same could be read differently by someone else.
            found.next().filter(|_| found.next().is_none()).map(|(_, value)| value.into_owned())
        };
        let field = |name: &str| field(name).ok_or_else(invalid);
        let relay = Url::parse(&field("relay")?).ok().filter(is_protected).ok_or_else(invalid)?;
        Ok(Self { relay, hub: field("hub")?, key: field("key")?.parse()?, code: field("code")? })
    }
}

/// An app that reaches its hub through a relay.
#[derive(Clone, Debug)]
pub struct App {
    pub http: Client,
    pub relay: Url,
    pub hub: String,
    pub key: PublicKey,
    pub identity: Identity,
}

impl App {
    /// Each connection carries one HTTP connection to the hub's API.
    pub async fn connect(&self) -> Result<Secured<impl Bytes + use<>>> {
        let mut address = self.relay.clone();
        let not_an_address = || Error::invalid("invalid_relay", "This is not the address of a relay.");
        address
            .path_segments_mut()
            .map_err(|()| not_an_address())?
            .pop_if_empty()
            .extend(["v1", "connect", &self.hub]);
        let socket = dial(&self.http, address, None).await?;
        connect(bytes(socket), &self.identity, self.key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link {
        let key = Identity::new(&Identity::generate().unwrap()).unwrap().public();
        let relay = "https://relay.example/below/".parse().unwrap();
        Link { relay, hub: "ab12".into(), key, code: "ABCD-EFGH".into() }
    }

    #[test]
    fn a_link_survives_being_shown_and_read() {
        let link = link();
        assert_eq!(link.to_string().parse::<Link>().unwrap(), link);
        assert!(!format!("{link:?}").contains("ABCD"));
    }

    #[test]
    fn a_wrong_link_is_refused() {
        let good = link().to_string();
        for wrong in [
            String::new(),
            good.replace("huxflux:", "https:"),
            good.replace("https%3A", "http%3A"),
            good.replace("&key=", "&key=x"),
            good.replace("&code=", "&other="),
            format!("{good}&relay=https%3A%2F%2Fother.example"),
        ] {
            assert!(wrong.parse::<Link>().is_err(), "{wrong}");
        }
    }
}
