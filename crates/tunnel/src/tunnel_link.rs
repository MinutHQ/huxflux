//! What brings an app and its hub together.

use std::{fmt, str::FromStr};

use huxflux_kernel::{Error, Result, Token, is_protected};
use url::Url;

use crate::tunnel_identity::PublicKey;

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
const WAY: &str = "huxflux://hub";

/// How a machine finds its hub through a relay. The machine still needs a code or a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WayToHub {
    pub relay: Url,
    pub hub: String,
    pub key: PublicKey,
    /// For a relay that people sign in to. It opens only the way to this hub, for as long as the hub says so.
    pub pass: Option<Token>,
}

impl fmt::Display for WayToHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = fields(&self.relay, &self.hub, self.key);
        if let Some(pass) = &self.pass {
            fields.append_pair("pass", pass.reveal());
        }
        write!(f, "{WAY}?{}", fields.finish())
    }
}

impl FromStr for WayToHub {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let field = read(text, WAY)?;
        let (relay, key) = (relay(&field("relay")?)?, field("key")?.parse()?);
        // Two of them are as wrong as in any other field.
        let pass = if text.contains("&pass=") { Some(field("pass")?.into()) } else { None };
        Ok(Self { relay, hub: field("hub")?, key, pass })
    }
}

fn fields(relay: &Url, hub: &str, key: PublicKey) -> url::form_urlencoded::Serializer<'static, String> {
    let mut fields = url::form_urlencoded::Serializer::new(String::new());
    fields.append_pair("relay", relay.as_str()).append_pair("hub", hub).append_pair("key", &key.to_string());
    fields
}

fn invalid() -> Error {
    Error::invalid("invalid_link", "This is not a pairing link.")
}

/// Finds the fields of a link that begins with `start`.
fn read<'a>(text: &'a str, start: &str) -> Result<impl Fn(&str) -> Result<String> + use<'a>> {
    let rest = text.trim().strip_prefix(start).and_then(|rest| rest.strip_prefix('?'));
    let fields = rest.ok_or_else(invalid)?.as_bytes();
    Ok(move |name: &str| {
        let mut found = url::form_urlencoded::parse(fields).filter(|(key, _)| key == name);
        // Two of the same could be read differently by someone else.
        let one = found.next().filter(|_| found.next().is_none());
        one.map(|(_, value)| value.into_owned()).ok_or_else(invalid)
    })
}

fn relay(text: &str) -> Result<Url> {
    Url::parse(text).ok().filter(is_protected).ok_or_else(invalid)
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut fields = fields(&self.relay, &self.hub, self.key);
        fields.append_pair("code", &self.code);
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
        let field = read(text, START)?;
        let (relay, key) = (relay(&field("relay")?)?, field("key")?.parse()?);
        Ok(Self { relay, hub: field("hub")?, key, code: field("code")? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tunnel_identity::Identity;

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
    fn the_way_to_a_hub_has_no_code_and_is_no_pairing_link() {
        let Link { relay, hub, key, .. } = link();
        let way = WayToHub { relay, hub, key, pass: None };
        assert_eq!(way.to_string().parse::<WayToHub>().unwrap(), way);
        let with_pass = WayToHub { pass: Some("p&hunter2".to_owned().into()), ..way.clone() };
        assert_eq!(with_pass.to_string().parse::<WayToHub>().unwrap(), with_pass);
        assert!(format!("{with_pass}&pass=other").parse::<WayToHub>().is_err());
        assert!(!format!("{with_pass:?}").contains("hunter2"));
        assert!(way.to_string().parse::<Link>().is_err());
        assert!(way.to_string().parse::<Url>().is_ok(), "it can be used as an address");
        assert!(way.to_string().replace("https%3A", "http%3A").parse::<WayToHub>().is_err());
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
