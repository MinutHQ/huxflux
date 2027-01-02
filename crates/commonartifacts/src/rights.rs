use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

/// What someone may do with one artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Right {
    Read,
    /// Working with a page, such as voting. It never changes the artifact itself.
    Use,
    Comment,
    Write,
}

impl Right {
    pub const ALL: [Self; 4] = [Self::Read, Self::Use, Self::Comment, Self::Write];
}

/// One that a newer server invented is left out when it is read, because nobody here can know what it allows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(transparent)]
#[schema(as = CommonRights, value_type = Vec<Right>)]
pub struct Rights(BTreeSet<Right>);

impl Rights {
    pub fn all() -> Self {
        Self::from_iter(Right::ALL)
    }

    pub fn has(&self, right: Right) -> bool {
        self.0.contains(&right)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn and(&self, other: &Self) -> Self {
        Self(self.0.intersection(&other.0).copied().collect())
    }

    /// Without `read`, nothing else is worth anything.
    #[must_use]
    pub fn usable(self) -> Self {
        if self.has(Right::Read) { self } else { Self::default() }
    }

    /// What agents of the system that asks may do at first, if their person may do what `can` says. `is_pushed` is
    /// whether that system pushed the artifact for this person.
    #[must_use]
    pub fn of_agents_at_first(can: &Self, is_pushed: bool) -> Self {
        if is_pushed {
            can.and(&[Right::Read, Right::Write].into_iter().collect()).usable()
        } else {
            Self::default()
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Right> {
        self.0.iter().copied()
    }
}

impl FromIterator<Right> for Rights {
    fn from_iter<T: IntoIterator<Item = Right>>(rights: T) -> Self {
        Self(rights.into_iter().collect())
    }
}

impl<'de> Deserialize<'de> for Rights {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Known {
            Right(Right),
            Other(serde::de::IgnoredAny),
        }
        let rights = Vec::<Known>::deserialize(deserializer)?;
        Ok(rights
            .into_iter()
            .filter_map(|right| if let Known::Right(right) = right { Some(right) } else { None })
            .collect())
    }
}

/// The name of the agent, in UTF-8 with percent-encoding. A claim by the client.
pub const AGENT_HEADER: &str = "common-artifacts-agent";

/// For whom a request is. A server treats one that doesn't say so as one for an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Audience {
    Person,
    #[default]
    Agent,
}

impl Audience {
    pub const HEADER: &'static str = "common-artifacts-for";

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Agent => "agent",
        }
    }

    /// `None` if it is neither, which is an error and never a reason to guess.
    pub fn read(header: Option<&str>) -> Option<Self> {
        match header {
            Some("person") => Some(Self::Person),
            Some("agent") | None => Some(Self::Agent),
            Some(_) => None,
        }
    }
}

/// Who can do what with an artifact, as its home says it to one person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CommonAccess)]
pub struct Access {
    pub can: Rights,
    /// What this person's agents may do. Without it, nothing.
    #[serde(default)]
    pub agents: Rights,
    #[serde(default)]
    pub visible_to: VisibleTo,
}

impl Access {
    /// An agent never gets more than the person it works for, whatever a server says.
    pub fn of(&self, audience: Audience) -> Rights {
        match audience {
            Audience::Person => self.can.clone().usable(),
            Audience::Agent => self.can.and(&self.agents).usable(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum VisibleTo {
    Private,
    #[default]
    Shared,
    Public,
}

impl<'de> Deserialize<'de> for VisibleTo {
    /// Something new is shown as `shared`, which promises nothing.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "private" => Self::Private,
            "public" => Self::Public,
            _ => Self::Shared,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;

    fn access(can: &[Right], agents: &[Right]) -> Access {
        let rights = |rights: &[Right]| rights.iter().copied().collect();
        Access { can: rights(can), agents: rights(agents), visible_to: VisibleTo::Shared }
    }

    #[test]
    fn agents_never_get_more_than_their_person() {
        use Right::{Comment, Read, Use, Write};
        for (can, agents, expected) in [
            (vec![Read, Use, Write], vec![], vec![]),
            (vec![Read, Use, Write], vec![Read], vec![Read]),
            (vec![Read, Comment], vec![Read, Write], vec![Read]),
            (vec![Read, Write], vec![Write], vec![]),
            (vec![], vec![Read], vec![]),
        ] {
            let access = access(&can, &agents);
            assert_eq!(access.of(Audience::Agent), expected.into_iter().collect(), "{can:?} {agents:?}");
            assert_eq!(access.of(Audience::Person), can.into_iter().collect());
        }
    }

    #[test]
    fn a_request_that_does_not_say_for_whom_is_for_an_agent() {
        assert_eq!(Audience::read(None), Some(Audience::Agent));
        assert_eq!(Audience::read(Some("person")), Some(Audience::Person));
        for wrong in ["", "Person", "person, agent", "user"] {
            assert_eq!(Audience::read(Some(wrong)), None, "{wrong}");
        }
    }

    #[test]
    fn what_a_newer_server_says_gives_no_rights() {
        let read: Access =
            from_value(json!({ "can": ["read", "sell", 4], "visibleTo": "friends", "more": 1 })).unwrap();
        assert_eq!(read, access(&[Right::Read], &[]));
        assert_eq!(to_value(&read).unwrap(), json!({ "can": ["read"], "agents": [], "visibleTo": "shared" }));
    }
}
