use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_emoji::{MOST_EMOJI, ReactedBy, Reaction, checked, publish_reactions},
    agents_emoji_store::{add, reactions_on, remove},
    agents_entry_store::visible_entry,
    agents_model::agent_not_found,
    agents_replies::entry_not_found,
    agents_store,
};

/// The user's emoji on an entry. Those that aren't in `emoji` go away.
pub fn set_reactions(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: AgentId,
    entry: EntryId,
    emoji: &[String],
) -> Result<()> {
    caller.require_user()?;
    if emoji.len() > MOST_EMOJI {
        let text = format!("Put at most {MOST_EMOJI} emoji on one message.");
        return Err(Error::invalid("too_many_reactions", text));
    }
    let wanted = emoji.iter().map(|one| checked(one)).collect::<Result<Vec<_>>>()?;
    agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    visible_entry(tx.connection(), agent, entry)?.ok_or_else(entry_not_found)?;
    let mut has_changed = false;
    for old in reactions_on(tx.connection(), entry)? {
        if old.by == ReactedBy::User && !wanted.contains(&old.emoji.as_str()) {
            has_changed |= remove(tx.connection(), entry, old.by, &old.emoji)?;
        }
    }
    let at_ms = tx.now().as_millisecond();
    for emoji in wanted {
        let new = Reaction { emoji: emoji.into(), by: ReactedBy::User, at_ms };
        has_changed |= add(tx.connection(), (agent, entry), &new)?;
    }
    if has_changed { publish_reactions(tx, agent, entry) } else { Ok(()) }
}
