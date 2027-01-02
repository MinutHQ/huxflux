use huxflux_kernel::{AgentId, CredentialId, Error, MachineId, Result};
use huxflux_policy::{Scope, Subject};
use huxflux_profiles::{
    AccessInfo, access_in, check_reach, chosen_limits, credential_header, limits_of, limits_on,
};
use huxflux_protocol::{CredentialHeader, Limits};
use huxflux_sandboxes::{is_sandbox, reach_on};
use huxflux_tools::role;
use rusqlite::Connection;

use crate::{agents_model::agent_not_found, agents_store};

fn subject(connection: &Connection, agent: AgentId) -> Result<Subject> {
    Ok(Subject { agent, project: role(connection, agent)?.1 })
}

/// What the agent's programs can reach on its machine. Checks of its work get the same.
pub fn reach(connection: &Connection, agent: AgentId) -> Result<Limits> {
    let subject = subject(connection, agent)?;
    match agents_store::agent(connection, agent)? {
        Some(agent) => limits_on(connection, subject, agent.machine),
        None => limits_of(connection, subject),
    }
}

pub fn access(connection: &Connection, agent: AgentId) -> Result<AccessInfo> {
    agents_store::agent(connection, agent)?.ok_or_else(agent_not_found)?;
    access_in(connection, Scope::Agent(agent), Some(subject(connection, agent)?))
}

/// Two agents with the same choice can still reach different things, because they work in different sandboxes or on
/// different machines. So their places are compared too.
pub(crate) fn check_within(connection: &Connection, leader: Subject, worker: Subject) -> Result<()> {
    let place = |of: Subject| {
        let machine = agents_store::agent(connection, of.agent)?.ok_or_else(agent_not_found)?.machine;
        let reach = reach_on(connection, machine, chosen_limits(connection, of)?)?;
        Ok::<_, Error>((machine, reach))
    };
    let ((from, has), (to, gets)) = (place(leader)?, place(worker)?);
    check_reach(&gets, &has, from == to)
}

/// A machine gets a credential only while one of its agents may use it.
pub(crate) fn credential_on(
    connection: &Connection,
    machine: MachineId,
    id: CredentialId,
) -> Result<CredentialHeader> {
    // What is inside could keep it. There, the hub's own proxy adds it. Only what programs may read gets in.
    let is_sandbox = is_sandbox(connection, machine)?;
    for agent in agents_store::agents(connection)?.iter().filter(|agent| agent.machine == machine) {
        let limits = reach(connection, agent.id)?;
        let is_hidden = limits.credentials.iter().any(|used| used.id == id);
        if limits.readable.iter().any(|secret| secret.id == id) || is_hidden && !is_sandbox {
            return credential_header(connection, id);
        }
    }
    if is_sandbox {
        return Err(Error::denied("credential_not_used", "A sandbox never gets credentials."));
    }
    Err(Error::denied("credential_not_used", "No agent on this machine may use this credential."))
}
