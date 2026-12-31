//! The examples beside the draft, which every library in every language has to agree with.

use std::{collections::BTreeMap, net::IpAddr};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    Actor, Code, Collection, Kept, Manifest, Party, Rights, api_address, check_path, elsewhere, entered,
    hears_of_deletion, is_kind, is_public, kind_of,
};

fn read<T: DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text).unwrap()
}

#[derive(Deserialize)]
struct Pairs<R, W = String> {
    right: Vec<R>,
    wrong: Vec<W>,
}

#[test]
fn manifests() {
    #[derive(Deserialize)]
    struct Example {
        about: String,
        #[serde(default)]
        id: String,
        manifest: String,
        #[serde(default)]
        error: String,
        /// What the parsed manifest has, at least.
        #[serde(default)]
        has: BTreeMap<String, Value>,
    }
    let examples: Pairs<Example, Example> = read(include_str!("../examples/manifests.json"));
    for Example { about, id, manifest, has, .. } in examples.right {
        let (read, sealed) = Manifest::receive(&manifest).unwrap_or_else(|error| panic!("{about}: {error}"));
        assert_eq!((sealed.id, sealed.json), (id.clone(), manifest.clone()), "{about}");
        assert!(Manifest::open(&id, &manifest).is_ok(), "{about}");
        let read = serde_json::to_value(read).unwrap();
        for (field, expected) in has {
            assert_eq!(read[field], expected, "{about}");
        }
    }
    for Example { about, manifest, error, .. } in examples.wrong {
        assert!(Manifest::receive(&manifest).is_err(), "{about}");
        assert_eq!(error, Code::Invalid.as_str(), "{about}");
    }
}

#[test]
fn kinds() {
    #[derive(Deserialize)]
    struct Examples {
        making: Pairs<String>,
        types: Vec<(String, String)>,
    }
    let examples: Examples = read(include_str!("../examples/kinds.json"));
    for kind in examples.making.right {
        assert!(is_kind(&kind), "{kind:?}");
    }
    for kind in examples.making.wrong {
        assert!(!is_kind(&kind), "{kind:?}");
    }
    for (media_type, expected) in examples.types {
        assert_eq!(kind_of(&media_type), expected, "{media_type}");
    }
}

#[test]
fn deleted_artifacts() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Someone {
        person: String,
        is_agent: bool,
    }
    #[derive(Deserialize)]
    struct Example {
        about: String,
        asks: Someone,
        involved: Vec<Someone>,
        answer: String,
    }
    #[derive(Deserialize)]
    struct Examples {
        cases: Vec<Example>,
    }
    fn party(one: &Someone) -> Party<'_> {
        Party { person: &one.person, is_agent: one.is_agent }
    }
    let examples: Examples = read(include_str!("../examples/deleted.json"));
    for Example { about, asks, involved, answer } in &examples.cases {
        let involved: Vec<_> = involved.iter().map(party).collect();
        let code = if hears_of_deletion(party(asks), &involved) { Code::Gone } else { Code::NotFound };
        assert_eq!(serde_json::to_value(code).unwrap(), *answer, "{about}");
    }
}

#[test]
fn error_codes() {
    #[derive(Deserialize)]
    struct Examples {
        codes: BTreeMap<String, u16>,
    }
    let codes = read::<Examples>(include_str!("../examples/errors.json")).codes;
    assert_eq!(codes.len(), 11);
    for (name, status) in codes {
        let code = Code::read(status, Some(&name)).unwrap();
        assert_eq!((code.as_str(), code.status()), (name.as_str(), status));
    }
}

#[test]
fn agents_at_first() {
    #[derive(Deserialize)]
    struct Example {
        can: Rights,
        pushed: bool,
        agents: Rights,
    }
    #[derive(Deserialize)]
    struct Examples {
        examples: Vec<Example>,
    }
    for Example { can, pushed, agents } in read::<Examples>(include_str!("../examples/agents.json")).examples
    {
        assert_eq!(Rights::of_agents_at_first(&can, pushed), agents, "{can:?} {pushed}");
    }
}

#[test]
fn paths() {
    let examples: Pairs<String> = read(include_str!("../examples/paths.json"));
    for path in examples.right {
        assert_eq!(check_path(&path), Ok(()), "{path:?}");
    }
    for path in examples.wrong {
        assert!(check_path(&path).is_err(), "{path:?}");
    }
}

#[test]
fn addresses() {
    #[derive(Deserialize)]
    struct Networks {
        public: Vec<IpAddr>,
        private: Vec<IpAddr>,
    }
    #[derive(Deserialize)]
    struct Examples {
        entered: Pairs<(String, String)>,
        api: Pairs<(String, String)>,
        elsewhere: Pairs<String>,
        networks: Networks,
    }
    let examples: Examples = read(include_str!("../examples/addresses.json"));
    for (text, expected) in examples.entered.right {
        assert_eq!(entered(&text).unwrap().as_str(), expected);
    }
    for text in examples.entered.wrong {
        assert!(entered(&text).is_err(), "{text}");
    }
    let server = entered("https://acme.com").unwrap();
    for (api, expected) in examples.api.right {
        assert_eq!(api_address(&server, &api).unwrap().as_str(), expected);
    }
    for api in examples.api.wrong {
        assert!(api_address(&server, &api).is_err(), "{api}");
    }
    for address in examples.elsewhere.right {
        assert!(elsewhere(&server, &address).is_ok(), "{address}");
    }
    for address in examples.elsewhere.wrong {
        assert!(elsewhere(&server, &address).is_err(), "{address}");
    }
    for ip in examples.networks.public {
        assert!(is_public(ip), "{ip}");
    }
    for ip in examples.networks.private {
        assert!(!is_public(ip), "{ip}");
    }
}

#[test]
fn records() {
    #[derive(Deserialize)]
    struct Asks {
        person: String,
        agent: bool,
        can: Rights,
    }
    #[derive(Deserialize)]
    struct Added {
        person: String,
        agent: bool,
        own: bool,
    }
    #[derive(Deserialize)]
    struct Case {
        about: String,
        collection: Collection,
        asks: Asks,
        record: Added,
        add: String,
        see: bool,
        change: String,
        remove: String,
    }
    #[derive(Deserialize)]
    struct Examples {
        cases: Vec<Case>,
    }
    let said = |answer: Result<(), Code>| answer.map_or_else(|code| code.to_string(), |()| "ok".into());
    for case in read::<Examples>(include_str!("../examples/records.json")).cases {
        let Case { about, collection, asks, record, .. } = case;
        let actor = Actor { person: &asks.person, is_agent: asks.agent, rights: &asks.can };
        let kept = Kept { person: &record.person, is_by_agent: record.agent, is_only_own: record.own };
        let answers = (
            said(collection.may_add(actor)),
            collection.may_see(actor, kept),
            said(collection.may_change(actor, kept)),
            said(collection.may_remove(actor, kept)),
        );
        assert_eq!(answers, (case.add, case.see, case.change, case.remove), "{about}");
    }
}
