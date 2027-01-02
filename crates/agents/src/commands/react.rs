use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use serde::Deserialize;

use crate::{
    agents_emoji::{MOST_EMOJI, ReactedBy, Reaction, checked, publish_reactions},
    agents_emoji_store::{add, message_with, reactions_on, remove},
};

/// An agent doesn't know the IDs of messages, so it names one by its words.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct NewReaction {
    pub emoji: String,
    /// Without it, the newest message of the user.
    pub words: Option<String>,
    #[serde(default)]
    pub remove: bool,
}

/// The agent puts an emoji on a message that it got, or takes its own away.
pub fn react(tx: &mut Tx<'_>, caller: Caller, new: &NewReaction) -> Result<()> {
    let Caller::Agent(subject) = caller else {
        return Err(Error::denied("agents_only", "Only an agent reacts like this."));
    };
    let agent = subject.agent;
    let emoji = checked(&new.emoji)?;
    let words = new.words.as_deref().map(str::trim).filter(|words| !words.is_empty());
    let entry = message_with(tx.connection(), agent, words)?.ok_or_else(|| {
        Error::not_found(
            "message_not_found",
            "You got no message with these words. Copy a few of them exactly.",
        )
    })?;
    let by = ReactedBy::Agent;
    let has_changed = if new.remove {
        remove(tx.connection(), entry, by, emoji)?
    } else {
        let own = reactions_on(tx.connection(), entry)?.iter().filter(|one| one.by == by).count();
        if own >= MOST_EMOJI {
            return Err(Error::conflict("too_many_reactions", "You put enough emoji on this message."));
        }
        let at_ms = tx.now().as_millisecond();
        add(tx.connection(), (agent, entry), &Reaction { emoji: emoji.into(), by, at_ms })?
    };
    if has_changed { publish_reactions(tx, agent, entry) } else { Ok(()) }
}
