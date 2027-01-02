use huxflux_kernel::{AgentId, ProjectId, Result};
use huxflux_store::Tx;

use crate::{tools_model::Role, tools_store};

/// For the feature that decides about projects. An agent gets the tools of its new role from its next turn.
pub fn set_role(tx: &mut Tx<'_>, agent: AgentId, role: Role, project: Option<ProjectId>) -> Result<()> {
    tools_store::save_membership(tx.connection(), agent, role, project)
}
