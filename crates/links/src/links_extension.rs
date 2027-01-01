//! What a message between linked systems says about itself, in the metadata of A2A. Pure. `SPEC.md` describes it.

use huxflux_access::Person;
use huxflux_kernel::{Error, Result};
use huxflux_protocol::Tag;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The name of the extension of A2A, and of its field in `metadata`.
pub const EXTENSION: &str = "https://huxflux.dev/linked-agents/v1";
pub const EXTENSION_HEADER: &str = "A2A-Extensions";

/// Who wrote the message itself, and not only carried it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Sender {
    Person(Person),
    Agent { name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum To {
    Worker {},
    User {},
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<Sender>,
    /// The person for whom an agent writes.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub(crate) person: Option<Person>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tags: Vec<To>,
}

impl Signed {
    /// Nothing is said if the extension isn't there. Something wrong is an error, because it can't be ignored safely.
    pub fn read(metadata: Option<&Map<String, Value>>) -> Result<Self> {
        let Some(said) = metadata.and_then(|all| all.get(EXTENSION)) else { return Ok(Self::default()) };
        serde_json::from_value(said.clone()).map_err(|error| {
            Error::invalid("invalid_arguments", format!("The metadata for `{EXTENSION}` is wrong: {error}"))
        })
    }

    /// The person whose words these are. An agent's own words count as those of the person for whom it works.
    pub fn writer(&self) -> Option<Person> {
        match &self.from {
            Some(Sender::Person(person)) => Some(person.clone()),
            Some(Sender::Agent { .. }) => self.person.clone(),
            None => None,
        }
    }

    pub fn tags(&self) -> Vec<Tag> {
        let tag = |to: &To| match to {
            To::Worker {} => Tag::Worker {},
            To::User {} => Tag::User {},
        };
        self.tags.iter().map(tag).collect()
    }

    pub(crate) fn metadata(&self) -> Value {
        json!({ EXTENSION: self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(said: &Value) -> Result<Signed, &'static str> {
        let metadata = json!({ EXTENSION: said });
        Signed::read(metadata.as_object()).map_err(|error| error.code())
    }

    #[test]
    fn the_writer_is_who_wrote_it_or_for_whom() {
        let kim = json!({ "id": "kim", "name": "Kim" });
        let person = json!({ "kind": "person", "id": "robin", "name": "Robin" });
        let agent = json!({ "kind": "agent", "name": "Helper" });
        for (said, expected) in [
            (json!({ "from": person }), Some("robin")),
            // Robin's words stay Robin's, whoever the bot works for.
            (json!({ "from": person, "for": kim }), Some("robin")),
            (json!({ "from": agent, "for": kim }), Some("kim")),
            (json!({ "from": agent }), None),
            (json!({ "for": kim }), None),
            (json!({}), None),
        ] {
            let writer = read(&said).unwrap().writer();
            assert_eq!(writer.as_ref().map(|person| person.id.as_str()), expected, "{said}");
        }
        assert_eq!(Signed::read(None).unwrap(), Signed::default());
    }

    #[test]
    fn what_it_does_not_know_is_refused() {
        assert_eq!(read(&json!({ "from": { "kind": "user" } })), Err("invalid_arguments"));
        assert_eq!(read(&json!({ "tags": [{ "kind": "bot", "bot": "x" }] })), Err("invalid_arguments"));
        let both = read(&json!({ "tags": [{ "kind": "user" }, { "kind": "worker" }] })).unwrap();
        assert_eq!(both.tags(), [Tag::User {}, Tag::Worker {}]);
    }
}
