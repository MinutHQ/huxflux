use huxflux_kernel::{ProjectId, Result};
use huxflux_store::Tx;
use huxflux_tools::members;

use crate::{agents_flow::go_on, agents_limits::Limits, agents_limits_store};

/// For the feature that decides about projects. Agents that waited go on at once if they may.
pub fn set_limits(tx: &mut Tx<'_>, project: ProjectId, limits: Limits) -> Result<()> {
    agents_limits_store::save_limits(tx.connection(), project, limits)?;
    for (agent, _) in members(tx.connection(), project)? {
        go_on(tx, agent)?;
    }
    Ok(())
}
