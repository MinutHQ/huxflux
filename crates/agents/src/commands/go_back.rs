use huxflux_kernel::{AgentId, EntryId, Error, Result, VersionId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_model::agent_not_found, agents_store, agents_versions::Target, agents_versions_flow::go_to,
    agents_versions_store,
};

/// Takes the conversation back to just before a message. What was said since stays as the version that this returns.
/// Commits are never undone.
pub fn go_back(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    to: EntryId,
    files: bool,
) -> Result<Option<VersionId>> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let turns = agents_versions_store::turns(tx.connection(), id)?;
    let turn = turns.iter().find(|turn| turn.message == to && !turn.hidden).ok_or_else(not_a_point)?;
    go_to(tx, caller, id, Target::Before(turn.id), files)
}

pub(crate) fn not_a_point() -> Error {
    let text = "Choose a message in this conversation that the agent started to work on.";
    Error::not_found("not_a_point", text)
}
