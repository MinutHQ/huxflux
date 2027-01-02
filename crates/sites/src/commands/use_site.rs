use huxflux_agents::{agent, reach};
use huxflux_kernel::{Error, Result};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, Level, authorize, level_for};
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_store::{NewEvent, Tx};

use crate::{
    sites_events::SiteEvent,
    sites_model::{AllowedSite, Permit, checked, summary},
    sites_store,
};

/// What an agent may use in the user's Chrome now. With `new`, it wants to open this site too, and the user is asked
/// if they haven't allowed it yet.
pub fn use_site(tx: &mut Tx<'_>, caller: Caller, new: Option<&str>) -> Result<Attempted<Permit>> {
    let Caller::Agent(subject) = caller else {
        return Err(Error::denied("agent_only", "Only an agent can ask for this."));
    };
    let limits = reach(tx.connection(), subject.agent)?;
    if (limits.browser, limits.runs_in, limits.level)
        != (Browser::Chrome, RunsIn::Machine, AccessLevel::Limited)
    {
        let text = "You may not use the user's Chrome. Only the user can change that.";
        return Err(Error::denied("chrome_not_given", text));
    }
    // Also for sites that were allowed before the user chose this.
    if level_for(tx.connection(), subject, Action::UseSite)? == Level::Never {
        return Ok(Attempted::NotAllowed(Decision::Denied));
    }
    let agent = agent(tx.connection(), subject.agent)?;
    let known = sites_store::sites(tx.connection(), subject.agent)?;
    let mut sites: Vec<String> =
        known.into_iter().filter(|known| known.machine == agent.machine).map(|known| known.site).collect();
    if let Some(site) = new.filter(|new| !sites.iter().any(|site| site == new)) {
        checked(site)?;
        let attempt = Attempt {
            action: Action::UseSite,
            // An approval for one computer doesn't count on another.
            target: format!("{site} on {}", agent.machine),
            summary: summary(site),
            passed_gates: Vec::new(),
        };
        let decision = authorize(tx, caller, attempt)?;
        if decision != Decision::Allowed {
            return Ok(Attempted::NotAllowed(decision));
        }
        let (site, allowed_at_ms) = (site.to_owned(), tx.now().as_millisecond());
        let allowed = AllowedSite { site: site.clone(), machine: agent.machine, allowed_at_ms };
        sites_store::save(tx.connection(), subject.agent, &allowed)?;
        let event = SiteEvent::Allowed { site: site.clone(), machine: agent.machine };
        tx.publish(NewEvent::new(format!("agent:{}", subject.agent), None, &event)?)?;
        sites.push(site);
    }
    Ok(Attempted::Done(Permit { name: agent.name, sites }))
}
