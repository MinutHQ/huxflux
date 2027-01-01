//! Bots of other systems, and whose words they may bring here. Pure.

use huxflux_kernel::{Error, FileHash, LinkId, Result, harmless_name};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const MOST_PEOPLE: usize = 500;
const MOST_ID: usize = 200;
const MOST_DESCRIPTION: usize = 500;

/// Someone in another system, as that system names them. They have no account here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = OutsidePerson)]
pub struct Person {
    /// Names can be the same, and this can't.
    pub id: String,
    pub name: String,
}

/// Whose words a bot may bring here. Everyone but the user stays a guest: they can't approve anything, change settings
/// or invite others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Writers {
    /// Only the user.
    Me {},
    /// These as well.
    People { people: Vec<Person> },
    /// Everyone whom its own system lets use it, also people added later. They can have workers run code on the user's
    /// machines, use up the user's subscription and read what workers answer. Tell the user before they choose this.
    Everyone {
        #[serde(default)]
        except: Vec<Person>,
    },
}

/// Another system that the user has signed in to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SystemLink)]
pub struct Link {
    pub id: LinkId,
    /// Its name.
    pub system: String,
    /// Who the user is there.
    pub person: Person,
    pub created_at_ms: i64,
}

/// What an outside agent has that came with a link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Bot {
    pub link: LinkId,
    /// The name of the system where it lives. Always show it with the bot.
    pub system: String,
    pub description: String,
    /// Load it from `/v1/files/{hash}`. The hub has fetched it once and keeps it.
    pub picture: Option<FileHash>,
    pub writers: Writers,
}

/// A bot as its system lists it.
#[derive(Clone, Debug)]
pub struct NewBot {
    /// Its ID there.
    pub code: String,
    pub name: String,
    pub description: String,
    pub picture: Option<FileHash>,
    pub writers: Writers,
}

impl Person {
    /// With a name that can be shown, and read by agents.
    pub fn checked(self) -> Result<Self> {
        let is_wrong = |letter: char| letter.is_control() || letter.is_whitespace();
        if self.id.is_empty() || self.id.len() > MOST_ID || self.id.contains(is_wrong) {
            return Err(Error::invalid("invalid_person", "A person needs an ID of 1 to 200 letters."));
        }
        Ok(Self { name: harmless_name(&self.name), id: self.id })
    }
}

impl Writers {
    pub(crate) fn checked(self) -> Result<Self> {
        let all = |people: Vec<Person>| {
            if people.len() > MOST_PEOPLE {
                return Err(Error::invalid("too_many_people", "Choose at most 500 people."));
            }
            people.into_iter().map(Person::checked).collect::<Result<Vec<_>>>()
        };
        Ok(match self {
            Self::Me {} => Self::Me {},
            Self::People { people } => Self::People { people: all(people)? },
            Self::Everyone { except } => Self::Everyone { except: all(except)? },
        })
    }

    /// Returns the guest who wrote, or nobody if it was the user.
    pub(crate) fn check(&self, user: &Person, from: Option<Person>) -> Result<Option<Person>> {
        let from = from.ok_or_else(|| {
            let text = "Say who wrote this. Messages of a bot need the ID and the name of that person.";
            Error::invalid("writer_missing", text)
        })?;
        let from = from.checked()?;
        if from.id == user.id {
            return Ok(None);
        }
        let is_in = |people: &[Person]| people.iter().any(|person| person.id == from.id);
        let may_write = match self {
            Self::Me {} => false,
            Self::People { people } => is_in(people),
            Self::Everyone { except } => !is_in(except),
        };
        if !may_write {
            let text = "The user of this hub doesn't take messages of this person.";
            return Err(Error::denied("writer_not_allowed", text));
        }
        Ok(Some(from))
    }
}

impl NewBot {
    pub(crate) fn checked(self) -> Result<Self> {
        let code = Person { id: self.code, name: self.name }.checked()?;
        let description = self.description.chars().filter(|letter| !letter.is_control());
        Ok(Self {
            code: code.id,
            name: code.name,
            description: description.take(MOST_DESCRIPTION).collect(),
            picture: self.picture,
            writers: self.writers.checked()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str) -> Person {
        Person { id: id.into(), name: id.to_uppercase() }
    }

    #[test]
    fn a_bot_brings_only_the_words_of_those_whom_the_user_chose() {
        let (me, kim, robin) = (person("me"), person("kim"), person("robin"));
        let only_me = Writers::Me {};
        let some = Writers::People { people: vec![kim.clone()] };
        let all = Writers::Everyone { except: vec![robin.clone()] };
        for (writers, from, expected) in [
            (&only_me, &me, Ok(None)),
            (&only_me, &kim, Err("writer_not_allowed")),
            (&some, &kim, Ok(Some(kim.clone()))),
            (&some, &robin, Err("writer_not_allowed")),
            (&all, &kim, Ok(Some(kim.clone()))),
            (&all, &robin, Err("writer_not_allowed")),
            (&all, &me, Ok(None)),
        ] {
            let found = writers.check(&me, Some(from.clone())).map_err(|error| error.code());
            assert_eq!(found, expected, "{writers:?} {from:?}");
        }
        assert_eq!(all.check(&me, None).unwrap_err().code(), "writer_missing");
    }

    #[test]
    fn the_name_of_the_user_makes_nobody_the_user() {
        let (me, other) = (person("me"), Person { id: "ME".into(), name: "ME".into() });
        let all = Writers::Everyone { except: Vec::new() };
        assert_eq!(all.check(&me, Some(other.clone())).ok(), Some(Some(other)));
        for id in ["", "me\n", " me"] {
            let from = Person { id: id.into(), name: "x".into() };
            assert_eq!(all.check(&me, Some(from)).unwrap_err().code(), "invalid_person");
        }
    }
}
