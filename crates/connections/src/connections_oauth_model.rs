//! Signing in as the MCP specification asks for it, which is OAuth 2.1 and nothing of our own. Pure.

use std::collections::BTreeMap;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use huxflux_access::SCOPE;
use huxflux_kernel::{is_protected, is_this_computer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

/// Before what such a client has registered.
const REGISTERED: &str = "reg_";
const LONGEST_REGISTRATION: usize = 2000;

/// A system that wants to connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Client {
    pub(crate) id: String,
    pub(crate) name: String,
    /// Where it proved that it is at home.
    pub(crate) address: Option<String>,
    pub(crate) logo: Option<Url>,
    redirects: Vec<String>,
}

/// What a client says about itself, in its own document (Client ID Metadata Documents) or when it registers (RFC 7591).
#[derive(Debug, Deserialize)]
pub(crate) struct About {
    client_id: Option<String>,
    client_name: Option<String>,
    logo_uri: Option<String>,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

/// The address of a document, if the ID is one. It has to be written the one usual way.
pub(crate) fn document_of(id: &str) -> Option<Url> {
    let url = Url::parse(id).ok()?;
    let is_plain = url.username().is_empty() && url.password().is_none() && url.fragment().is_none();
    (url.scheme() == "https" && url.path() != "/" && is_plain && url.as_str() == id).then_some(url)
}

impl Client {
    /// `None` if the document isn't about this client.
    pub(crate) fn of_document(address: &Url, document: &[u8]) -> Option<Self> {
        let about: About = serde_json::from_slice(document).ok()?;
        let id = about.client_id.filter(|id| id == address.as_str())?;
        let host = address.host_str()?.to_owned();
        Some(Self {
            id,
            name: about.client_name.unwrap_or_else(|| host.clone()),
            address: Some(address.port().map_or(host.clone(), |port| format!("{host}:{port}"))),
            logo: about.logo_uri.and_then(|logo| logo.parse().ok()),
            redirects: about.redirect_uris,
        })
    }

    /// Its ID holds all that it said, so strangers can't make the hub keep anything.
    pub(crate) fn register(about: About) -> Option<Self> {
        let name = about.client_name.unwrap_or_else(|| "Without a name".into());
        let all = (name, about.redirect_uris);
        if all.1.is_empty() || !all.1.iter().all(|redirect| is_redirect(redirect)) {
            return None;
        }
        let id = format!("{REGISTERED}{}", BASE64.encode(serde_json::to_vec(&all).ok()?));
        (id.len() <= LONGEST_REGISTRATION).then_some(Self {
            id,
            name: all.0,
            address: None,
            logo: None,
            redirects: all.1,
        })
    }

    pub(crate) fn registered(id: &str) -> Option<Self> {
        let all = BASE64.decode(id.strip_prefix(REGISTERED)?).ok()?;
        let (name, redirects) = serde_json::from_slice(&all).ok()?;
        Some(Self { id: id.into(), name, address: None, logo: None, redirects })
    }

    pub(crate) fn described(&self) -> Value {
        json!({
            "client_id": self.id, "client_name": self.name, "redirect_uris": self.redirects,
            "token_endpoint_auth_method": "none", "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"], "scope": SCOPE,
        })
    }

    /// Where to go back to, if the client has said that this is one of its addresses.
    pub(crate) fn redirect(&self, wanted: &str) -> Option<Url> {
        let is_known = self.redirects.iter().any(|known| known == wanted || is_same_program(known, wanted));
        (is_known && is_redirect(wanted)).then(|| wanted.parse().ok())?
    }
}

fn is_redirect(text: &str) -> bool {
    Url::parse(text).is_ok_and(|url| {
        is_protected(&url)
            && url.fragment().is_none()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// A program on a computer gets another port each time (RFC 8252).
fn is_same_program(known: &str, wanted: &str) -> bool {
    let without_port = |text: &str| {
        let mut url = Url::parse(text).ok().filter(|url| url.scheme() == "http" && is_this_computer(url))?;
        url.set_port(None).ok()?;
        Some(url)
    };
    without_port(known).is_some_and(|known| without_port(wanted) == Some(known))
}

/// Form fields or a query. `None` if one comes twice, which OAuth forbids.
pub(crate) fn fields(content: &[u8]) -> Option<BTreeMap<String, String>> {
    let mut all = BTreeMap::new();
    for (name, value) in form_urlencoded::parse(content).into_owned() {
        if all.insert(name, value).is_some() {
            return None;
        }
    }
    Some(all)
}

/// The address here that a token should be for, one way of writing it. Without one, it is for everything here.
pub(crate) fn audience(wanted: Option<&str>, origin: &str) -> Option<String> {
    let Some(wanted) = wanted else { return Some(origin.into()) };
    let url = Url::parse(wanted).ok()?;
    let wanted = url.as_str().trim_end_matches('/');
    [String::new(), "/mcp".into(), "/a2a".into()]
        .into_iter()
        .map(|path| format!("{origin}{path}"))
        .find(|known| known == wanted)
}

/// SHA-256 in hex, as this hub saves it. Only the method `S256` has this form.
pub(crate) fn challenge(text: &str) -> Option<String> {
    let hash = BASE64.decode(text).ok().filter(|hash| hash.len() == 32)?;
    Some(hash.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}")))
}

/// RFC 9728. `path` is empty for the whole hub.
pub(crate) fn resource(origin: &str, path: &str) -> Value {
    json!({
        "resource": format!("{origin}{path}"), "resource_name": "Huxflux", "authorization_servers": [origin],
        "scopes_supported": [SCOPE], "bearer_methods_supported": ["header"],
    })
}

/// RFC 8414.
pub(crate) fn server(origin: &str) -> Value {
    json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "revocation_endpoint": format!("{origin}/oauth/revoke"),
        "registration_endpoint": format!("{origin}/oauth/register"),
        "scopes_supported": [SCOPE],
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })
}

/// What a system gets.
#[derive(Serialize)]
pub(crate) struct Given {
    pub(crate) access_token: String,
    pub(crate) token_type: &'static str,
    pub(crate) expires_in: i64,
    pub(crate) refresh_token: String,
    pub(crate) scope: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "https://agents.example/client.json";

    fn about(redirects: &[&str]) -> About {
        let redirect_uris = redirects.iter().map(|redirect| (*redirect).into()).collect();
        About { client_id: None, client_name: Some("Helper".into()), logo_uri: None, redirect_uris }
    }

    #[test]
    fn a_document_is_only_about_its_own_address() {
        let address = document_of(AT).unwrap();
        let document =
            |id: &str| json!({ "client_id": id, "redirect_uris": ["https://a.dev/back"] }).to_string();
        let client = Client::of_document(&address, document(AT).as_bytes()).unwrap();
        assert_eq!(
            (client.name.as_str(), client.address.as_deref()),
            ("agents.example", Some("agents.example"))
        );
        let other = document("https://other.example/client.json");
        assert_eq!(Client::of_document(&address, other.as_bytes()), None);
        for wrong in [
            "http://agents.example/client.json",
            "https://agents.example",
            "https://agents.example/",
            "https://agents.example/a/../client.json",
            "https://me@agents.example/client.json",
            "https://agents.example/client.json#x",
            "https://AGENTS.example/client.json",
            "helper",
        ] {
            assert_eq!(document_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_registration_is_all_in_its_id_and_proves_nothing() {
        let client = Client::register(about(&["http://127.0.0.1/back"])).unwrap();
        assert_eq!(Client::registered(&client.id).unwrap(), client);
        assert_eq!(client.address, None);
        for wrong in [&[][..], &["http://a.dev/back"], &["app://back"], &["https://a.dev/back#x"]] {
            assert_eq!(Client::register(about(wrong)), None, "{wrong:?}");
        }
        let long = format!("https://a.dev/{}", "x".repeat(LONGEST_REGISTRATION));
        assert_eq!(Client::register(about(&[&long])), None);
        for wrong in ["reg_", "reg_x", "other", ""] {
            assert_eq!(Client::registered(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_browser_goes_only_where_the_client_said() {
        let client = Client::register(about(&["https://a.dev/back", "http://127.0.0.1:80/back"])).unwrap();
        for (wanted, expected) in [
            ("https://a.dev/back", true),
            ("http://127.0.0.1:4711/back", true),
            ("http://127.0.0.1:4711/other", false),
            ("http://localhost:4711/back", false),
            ("https://a.dev/back/", false),
            ("https://a.dev/back?x=1", false),
            ("https://a.dev:444/back", false),
            ("https://a.dev.evil.dev/back", false),
        ] {
            assert_eq!(client.redirect(wanted).is_some(), expected, "{wanted}");
        }
        let careless = Client { redirects: vec!["http://a.dev/back".into()], ..client };
        assert_eq!(careless.redirect("http://a.dev/back"), None, "others could read the answer");
    }

    #[test]
    fn a_token_is_only_for_something_here() {
        let of = |wanted| audience(wanted, "https://hub.example");
        assert_eq!(of(None).unwrap(), "https://hub.example");
        assert_eq!(of(Some("https://HUB.example/")).unwrap(), "https://hub.example");
        assert_eq!(of(Some("https://hub.example/mcp")).unwrap(), "https://hub.example/mcp");
        for wrong in ["https://other.example/mcp", "https://hub.example/v1", "https://hub.example/mcp?x", "x"]
        {
            assert_eq!(of(Some(wrong)), None, "{wrong}");
        }
    }

    #[test]
    fn a_field_that_comes_twice_is_refused() {
        assert_eq!(fields(b"a=1&b=x%20y+z").unwrap()["b"], "x y z");
        assert_eq!(fields(b"a=1&a=2"), None);
    }

    #[test]
    fn only_a_hash_is_a_challenge() {
        assert_eq!(challenge("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM").unwrap().len(), 64);
        for wrong in ["", "dBjftJeZ4CVP", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-c="] {
            assert_eq!(challenge(wrong), None, "{wrong}");
        }
    }
}
