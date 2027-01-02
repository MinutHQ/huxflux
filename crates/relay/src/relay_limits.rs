//! How much room there is, and for whom.

use std::{collections::BTreeSet, time::Duration};

use crate::relay_names::Names;

#[derive(Clone, Debug)]
pub struct Limits {
    pub hubs: usize,
    /// Of each hub.
    pub connections: usize,
    /// Of each person who signed in.
    pub hubs_each: usize,
    /// `None` allows every hub.
    pub allowed: Option<BTreeSet<String>>,
    /// Where hubs that want one get a web address. `None` gives them none.
    pub names: Option<Names>,
    /// Of strangers who come to the web address of each hub. They never take the room of apps.
    pub visitors: usize,
    /// How long a hub is away before its user's devices are told. `None` never tells them.
    pub away: Option<Duration>,
    /// Whether push services may be in the relay's own network.
    pub push_anywhere: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hubs: 10_000,
            connections: 100,
            hubs_each: 50,
            allowed: None,
            names: None,
            visitors: 50,
            away: Some(Duration::from_mins(10)),
            push_anywhere: false,
        }
    }
}
