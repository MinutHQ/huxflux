//! Whose words an outside agent brings. Read in the transaction that acts, so that a change of the user counts at once.

use huxflux_access::{Person, writer};
use huxflux_agents::NewMessage;
use huxflux_kernel::{ConnectionId, Error, Result};
use huxflux_protocol::Tag;
use rusqlite::Connection;
use serde::Serialize;

/// Who wrote something, as the other system says, and who it is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Voice {
    pub from: Option<Person>,
    pub tags: Vec<Tag>,
}

impl Voice {
    pub(crate) fn is_silent(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn is_for_worker(&self) -> bool {
        self.tags.is_empty() || self.tags.contains(&Tag::Worker {})
    }

    /// The guest who wrote, or nobody if it was the user. An error if the user doesn't take their words.
    pub(crate) fn guest(&self, connection: &Connection, me: ConnectionId) -> Result<Option<Person>> {
        writer(connection, me, self.from.clone())
    }

    pub(crate) fn message(&self, text: &str, guest: Option<Person>) -> NewMessage {
        NewMessage { text: text.into(), tags: self.tags.clone(), guest, ..NewMessage::default() }
    }
}

/// For what only the user or a bot of theirs may do.
pub(crate) fn no_guest(guest: Option<&Person>, text: &str) -> Result<()> {
    if guest.is_some() { Err(Error::denied("guest_not_allowed", text)) } else { Ok(()) }
}
