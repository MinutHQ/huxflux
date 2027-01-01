use huxflux_agents::agent;
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{sites_events::SiteEvent, sites_store};

/// Takes a site back. It counts from the agent's next command in the browser on, also in the middle of a turn.
pub fn forget_site(tx: &mut Tx<'_>, caller: Caller, id: AgentId, site: &str) -> Result<()> {
    caller.require_user()?;
    agent(tx.connection(), id)?;
    if !sites_store::remove(tx.connection(), id, site)? {
        return Err(Error::not_found("site_not_found", "This agent may not use this site anyway."));
    }
    let event = SiteEvent::Forgotten { site: site.into() };
    tx.publish(NewEvent::new(format!("agent:{id}"), Some(caller.name()), &event)?)?;
    Ok(())
}
