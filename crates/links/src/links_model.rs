use std::collections::BTreeMap;

use huxflux_access::{Link, Person, Rights, Writers};
use huxflux_kernel::{ConnectionId, Error, LinkId, Result};
use huxflux_outbound::Credentials;
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

use crate::links_protocol::Found;

/// Another system that the user has signed in to, and its bots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = LinkedSystem)]
pub struct Linked {
    #[serde(flatten)]
    pub link: Link,
    /// Its address, as the user entered it.
    pub url: String,
    /// The bots that may work here. `/v1/connections` says more about each.
    pub bots: Vec<ConnectionId>,
    pub state: LinkState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// The other system doesn't know the newest state yet. The hub goes on trying.
    Connecting,
    /// Messages go in both directions.
    Connected,
    /// This hub reaches the bots, but they can't start anything here. They can once agents outside may reach this hub
    /// through the relay.
    OneWay,
}

/// A bot that the user could let in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct OfferedBot {
    /// Its ID in the other system.
    pub code: String,
    pub name: String,
    pub description: String,
    /// Who else can use it there. Each can be chosen for `writers`.
    pub people: Vec<Person>,
}

/// What the user agrees to before anything is linked. Show both directions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkProposal {
    /// For ten minutes.
    pub id: String,
    /// The name of the other system.
    pub system: String,
    pub url: String,
    /// As whom the user signed in there. Show it, so that nobody links the wrong account unnoticed.
    pub person: Person,
    /// What this hub sees there, and what it sends: for the first direction.
    pub bots: Vec<OfferedBot>,
    /// Whether bots could reach this hub now, for the other direction. What they may do here is what the user chooses
    /// for each in `rights`.
    pub can_reach_hub: bool,
}

/// What the user lets one bot do here.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BotChoice {
    pub code: String,
    /// The limit for everyone who writes through it.
    pub rights: Rights,
    /// Whose words it may bring. Without a choice, only the user's.
    #[serde(default = "only_me")]
    pub writers: Writers,
}

const fn only_me() -> Writers {
    Writers::Me {}
}

/// A sign-in that is finished, and that the user has to agree to.
#[derive(Clone)]
pub struct Ready {
    pub(crate) system: String,
    pub(crate) url: Url,
    pub(crate) api: Url,
    pub(crate) person: Person,
    pub(crate) bots: Vec<Found>,
    pub(crate) credentials: Credentials,
}

/// The pictures of bots, by the code of each.
pub type Pictures = BTreeMap<String, Vec<u8>>;

/// The bots that were chosen, as their system describes them.
pub(crate) fn chosen(found: &[Found], choices: Vec<BotChoice>) -> Result<Vec<(Found, BotChoice)>> {
    if choices.is_empty() {
        return Err(Error::invalid("no_bots", "Choose at least one bot."));
    }
    let find = |choice: BotChoice| {
        let bot = found.iter().find(|bot| bot.code == choice.code).cloned();
        let missing = || Error::not_found("bot_not_found", "The other system has no such bot for you.");
        Ok((bot.ok_or_else(missing)?, choice))
    };
    choices.into_iter().map(find).collect()
}

pub(crate) fn offered(found: &[Found]) -> Vec<OfferedBot> {
    let offer = |bot: &Found| OfferedBot {
        code: bot.code.clone(),
        name: bot.name.clone(),
        description: bot.description.clone(),
        people: bot.people.clone(),
    };
    found.iter().map(offer).collect()
}

/// How to reach the system of a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct System {
    pub(crate) link: LinkId,
    pub(crate) url: String,
    pub(crate) api: String,
    pub(crate) told: Option<String>,
    pub(crate) tries: u32,
    pub(crate) next_at_ms: i64,
    pub(crate) read_at_ms: i64,
}

/// A message on its way to a bot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Call {
    /// What the bot works on, once it has the message.
    pub(crate) task: Option<String>,
    pub(crate) tries: u32,
    pub(crate) next_at_ms: i64,
    pub(crate) began_at_ms: i64,
}

const MOST_WAIT_MS: i64 = 5 * 60 * 1000;

/// Waits longer and longer.
pub(crate) fn wait_ms(tries: u32) -> i64 {
    1000_i64.saturating_mul(1_i64 << tries.min(20)).min(MOST_WAIT_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_longer_and_longer_up_to_a_limit() {
        let waits: Vec<_> = [0, 1, 4, 9, u32::MAX].map(wait_ms).into();
        assert_eq!(waits, [1000, 2000, 16_000, 300_000, 300_000]);
    }

    #[test]
    fn only_what_the_system_lists_can_be_chosen() {
        let choice = |code: &str| -> BotChoice {
            let rights = serde_json::json!({
                "repositories": [], "machines": [], "harnesses": [], "workers": 1, "tokens": 1,
                "access": { "runs_in": "machine", "level": "limited" },
            });
            serde_json::from_value(serde_json::json!({ "code": code, "rights": rights })).unwrap()
        };
        let helper = Found {
            code: "helper".into(),
            name: "Helper".into(),
            description: String::new(),
            picture: None,
            address: "https://a.example/".parse().unwrap(),
            people: vec![],
        };
        let codes = |choices| chosen(std::slice::from_ref(&helper), choices).map_err(|error| error.code());
        assert_eq!(codes(vec![choice("other")]).unwrap_err(), "bot_not_found");
        assert_eq!(codes(vec![]).unwrap_err(), "no_bots");
        assert_eq!(codes(vec![choice("helper")]).unwrap()[0].1.writers, Writers::Me {});
    }
}
