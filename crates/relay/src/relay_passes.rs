//! What a hub says about itself, and which machines without a sign-in of their own it lets come.

use std::collections::HashMap;

use huxflux_kernel::hash_secret;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

/// Of each hub.
const MOST: usize = 200;
/// Of a message with that many passes, or with the last words for all devices.
pub(crate) const LONGEST: usize = 64 * 1024;
const LONGEST_NAME: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct About {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) version: String,
}

/// The latest one counts. A relay without sign-in hears no name and no passes.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Said {
    #[serde(flatten)]
    pub(crate) about: About,
    /// The hashes of all passes that work now. Each opens connections to this hub, and nothing else here.
    #[serde(default)]
    pub(crate) passes: Vec<String>,
    /// Whether strangers may come to its web address.
    #[serde(default)]
    pub(crate) outside: bool,
}

impl Said {
    /// `None` if it can't be read.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let mut said: Self = serde_json::from_str(text).ok()?;
        for text in [&mut said.about.name, &mut said.about.version] {
            *text = text.chars().filter(|letter| !letter.is_control()).take(LONGEST_NAME).collect();
        }
        Some(said)
    }
}

/// By hash. What came with one ends when the hub takes it back.
#[derive(Default)]
pub(crate) struct Passes(HashMap<String, CancellationToken>);

impl Passes {
    pub(crate) fn find(&self, pass: &str) -> Option<CancellationToken> {
        self.0.get(&hash_secret(pass)).cloned()
    }

    pub(crate) fn set(&mut self, passes: Vec<String>) {
        let mut before = std::mem::take(&mut self.0);
        for hash in passes.into_iter().take(MOST) {
            let ended = before.remove(&hash).unwrap_or_default();
            self.0.insert(hash, ended);
        }
        for ended in before.into_values() {
            ended.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_that_is_taken_back_ends_and_the_others_go_on() {
        let mut passes = Passes::default();
        passes.set(vec![hash_secret("a"), hash_secret("b")]);
        let (a, b) = (passes.find("a").unwrap(), passes.find("b").unwrap());
        assert!(passes.find(&hash_secret("a")).is_none(), "what the relay knows opens nothing");
        passes.set(vec![hash_secret("b"), hash_secret("c")]);
        assert!(a.is_cancelled() && !b.is_cancelled());
        assert!(passes.find("a").is_none() && passes.find("b").is_some() && passes.find("c").is_some());
    }

    #[test]
    fn a_hub_can_not_say_more_than_there_is_room_for() {
        let hashes: Vec<_> = (0..=MOST).map(|n| hash_secret(&n.to_string())).collect();
        let text = serde_json::json!({ "name": "a\n".repeat(200), "passes": hashes }).to_string();
        assert!(text.len() < LONGEST);
        let said = Said::read(&text).unwrap();
        assert_eq!((said.about.name.len(), said.about.version.len()), (LONGEST_NAME, 0));
        let mut passes = Passes::default();
        passes.set(said.passes);
        assert_eq!(passes.0.len(), MOST);
        assert!(Said::read("name").is_none());
    }
}
