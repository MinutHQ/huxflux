use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_archive_flow::{go_on_deleting, publish, put_away},
    agents_archive_store::{self, Deletion},
    agents_events::AgentEvent,
    agents_model::agent_not_found,
    agents_store,
};

/// Deletes a chat with its workspace. Agents that it started stay. If work would be lost, the chat stays in the
/// archive, unless `discard_changes` is set. Calling it again lets one go whose machine was removed meanwhile.
pub fn delete_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId, discard_changes: bool) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if agents_archive_store::deletion(tx.connection(), id)?.is_none() {
        let waits = Some((Deletion::Waits, discard_changes));
        put_away(tx, Some(caller), &agent)?;
        agents_archive_store::save_deletion(tx.connection(), id, waits)?;
        publish(tx, id, Some(caller), &AgentEvent::Deleting {})?;
    }
    go_on_deleting(tx, id).map(drop)
}
