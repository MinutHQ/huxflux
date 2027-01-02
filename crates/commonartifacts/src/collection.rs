use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::{Code, Right, Rights};

const LONGEST_NAME: usize = 64;
pub(crate) const MOST_COLLECTIONS: usize = 50;

/// What a page keeps under one name, and who can do what with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Collection {
    pub add: Adds,
    pub see: Sees,
    pub change: Changes,
    /// A second record by the same person is refused.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub one_per_person: bool,
    /// From a newer version of the protocol.
    #[serde(flatten)]
    #[schema(ignore)]
    pub more: Map<String, Value>,
}

/// Who can add a record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Adds {
    #[default]
    Use,
    Write,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sees {
    /// Whoever can open the page.
    #[default]
    All,
    /// Only one's own. People with `write` see all.
    Own,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Changes {
    #[default]
    Own,
    /// Whoever can add one.
    All,
}

/// Who asks for something in a collection.
#[derive(Clone, Copy, Debug)]
pub struct Actor<'a> {
    /// The person, also if one of their agents asks.
    pub person: &'a str,
    pub is_agent: bool,
    pub rights: &'a Rights,
}

/// What the home remembers about a record, besides its value.
#[derive(Clone, Copy, Debug)]
pub struct Kept<'a> {
    /// The person who added it, also if one of their agents did.
    pub person: &'a str,
    pub is_by_agent: bool,
    /// Whether its collection was `see: own` when it was added. This promise stays, whatever a later version says.
    pub is_only_own: bool,
}

pub fn is_collection_name(name: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    (1..=LONGEST_NAME).contains(&name.len()) && name.bytes().all(is_plain)
}

impl Actor<'_> {
    /// An agent's records also belong to its person. Those of the person don't belong to the agent.
    fn owns(&self, kept: Kept<'_>) -> bool {
        self.person == kept.person && (!self.is_agent || kept.is_by_agent)
    }
}

impl Collection {
    pub(crate) fn is_possible(&self) -> bool {
        !(self.see == Sees::Own && self.change == Changes::All)
    }

    pub fn may_add(&self, actor: Actor<'_>) -> Result<(), Code> {
        let needed = match self.add {
            Adds::Use => Right::Use,
            Adds::Write => Right::Write,
        };
        if actor.rights.has(Right::Read) && actor.rights.has(needed) { Ok(()) } else { Err(Code::NotAllowed) }
    }

    pub fn may_see(&self, actor: Actor<'_>, kept: Kept<'_>) -> bool {
        let is_open = self.see == Sees::All && !kept.is_only_own;
        let sees_all = is_open || (actor.rights.has(Right::Write) && !actor.is_agent);
        actor.rights.has(Right::Read) && (sees_all || actor.owns(kept))
    }

    pub fn may_change(&self, actor: Actor<'_>, kept: Kept<'_>) -> Result<(), Code> {
        self.found(actor, kept)?;
        if actor.owns(kept) {
            return Ok(());
        }
        if self.change == Changes::All { self.may_add(actor) } else { Err(Code::NotAllowed) }
    }

    pub fn may_remove(&self, actor: Actor<'_>, kept: Kept<'_>) -> Result<(), Code> {
        self.found(actor, kept)?;
        if actor.owns(kept) || actor.rights.has(Right::Write) { Ok(()) } else { Err(Code::NotAllowed) }
    }

    /// What someone can't see doesn't exist for them.
    fn found(&self, actor: Actor<'_>, kept: Kept<'_>) -> Result<(), Code> {
        if self.may_see(actor, kept) { Ok(()) } else { Err(Code::NotFound) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_into_an_address() {
        for (name, fits) in
            [("votes", true), ("a-b_1", true), ("", false), ("a/b", false), ("é", false), ("a b", false)]
        {
            assert_eq!(is_collection_name(name), fits, "{name}");
        }
        assert!(is_collection_name(&"a".repeat(64)) && !is_collection_name(&"a".repeat(65)));
    }
}
