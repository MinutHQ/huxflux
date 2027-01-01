//! What a system says about itself and its bots, and what it is told. Pure. `SPEC.md` describes it.

use std::collections::BTreeMap;

use huxflux_access::Person;
use huxflux_commonartifacts::api_address;
use serde::{Deserialize, Serialize};
use url::Url;

pub(crate) const WELL_KNOWN: &str = ".well-known/linked-agents";
pub(crate) const VERSION: u32 = 1;
const MOST_AGENTS: usize = 100;
const A2A: &str = "1.0";

#[derive(Debug, Deserialize)]
pub(crate) struct Description {
    pub(crate) versions: Vec<u32>,
    pub(crate) name: String,
    /// Where the rest is, on the same server.
    pub(crate) api: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Listing {
    agents: Vec<Listed>,
}

/// A bot that may work for this person.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Listed {
    pub(crate) id: String,
    card: Card,
    /// Who else can use it there.
    #[serde(default)]
    pub(crate) people: Vec<Person>,
}

/// The parts of an agent card that matter here.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    name: String,
    #[serde(default)]
    description: String,
    icon_url: Option<String>,
    #[serde(default)]
    supported_interfaces: Vec<Interface>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Interface {
    url: String,
    protocol_binding: String,
    protocol_version: String,
}

/// A bot that this hub can work with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub(crate) code: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) picture: Option<String>,
    pub(crate) address: Url,
    pub(crate) people: Vec<Person>,
}

impl Listing {
    /// Those that can be reached at their own system, each once. The sign-in goes to them, so nobody else may get it.
    pub(crate) fn usable(self, server: &Url) -> Vec<Found> {
        let mut found: BTreeMap<String, Found> = BTreeMap::new();
        for Listed { id, card, people } in self.agents.into_iter().take(MOST_AGENTS) {
            let speaks =
                |one: &&Interface| one.protocol_binding == "HTTP+JSON" && one.protocol_version == A2A;
            let mut address = card.supported_interfaces.iter().filter(speaks);
            let Some(address) = address.find_map(|one| api_address(server, &one.url).ok()) else {
                continue;
            };
            let checked = Person { id: id.clone(), name: card.name }.checked();
            let Ok(Person { id: code, name }) = checked else { continue };
            let people = people.into_iter().filter_map(|person| person.checked().ok()).collect();
            let one =
                Found { code, name, description: card.description, picture: card.icon_url, address, people };
            found.entry(id).or_insert(one);
        }
        found.into_values().collect()
    }
}

/// What the other system needs to know. It replaces what it knew before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct News {
    /// Where this hub answers over A2A, if it can be reached now.
    pub(crate) address: Option<String>,
    /// All bots that may work here. Others may not any more.
    pub(crate) agents: Vec<Admitted>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Admitted {
    pub(crate) id: String,
    /// Missing if it has this key already.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
}

impl News {
    /// To compare, without anything secret.
    pub(crate) fn mark(&self) -> String {
        let codes: Vec<_> = self.agents.iter().map(|one| &one.id).collect();
        serde_json::json!([self.address, codes]).to_string()
    }

    pub(crate) fn has_keys(&self) -> bool {
        self.agents.iter().any(|one| one.key.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed(id: &str, url: &str) -> serde_json::Value {
        json!({ "id": id, "card": {
            "name": format!("Name of {id}"), "supportedInterfaces": [
                { "url": "https://a.example/rpc", "protocolBinding": "JSONRPC", "protocolVersion": "1.0" },
                { "url": url, "protocolBinding": "HTTP+JSON", "protocolVersion": "1.0" },
            ],
        }})
    }

    #[test]
    fn a_bot_elsewhere_never_gets_the_sign_in() {
        let server = "https://a.example/".parse().unwrap();
        let listing = json!({ "agents": [
            listed("good", "https://a.example/bots/good"), listed("path", "/bots/path"),
            listed("other", "https://b.example/bots/x"), listed("port", "https://a.example:444/x"),
            listed("plain", "http://a.example/x"), listed("inside", "http://127.0.0.1/x"),
            listed("good", "https://a.example/bots/again"), listed("with space", "/x"),
        ]});
        let listing: Listing = serde_json::from_value(listing).unwrap();
        let usable = listing.usable(&server);
        let addresses: Vec<_> = usable.iter().map(|one| one.address.as_str()).collect();
        assert_eq!(addresses, ["https://a.example/bots/good/", "https://a.example/bots/path/"]);
    }

    #[test]
    fn what_is_compared_has_no_key() {
        let agents = vec![Admitted { id: "helper".into(), key: Some("secret".into()) }];
        let news = News { address: None, agents };
        assert_eq!(news.mark(), r#"[null,["helper"]]"#);
        assert!(news.has_keys());
    }
}
