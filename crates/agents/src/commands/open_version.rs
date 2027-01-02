use huxflux_kernel::{AgentId, Result, VersionId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    agents_model::agent_not_found,
    agents_store,
    agents_versions::Target,
    agents_versions_flow::{go_to, version_not_found},
    agents_versions_store,
};

/// Returns to a version that the user left, such as to undo `go_back`. What the conversation is now becomes a version.
pub fn open_version(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    version: VersionId,
    files: bool,
) -> Result<Option<VersionId>> {
    caller.require_user()?;
    agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    agents_versions_store::version(tx.connection(), id, version)?.ok_or_else(version_not_found)?;
    go_to(tx, caller, id, Target::Version(version), files)
}
