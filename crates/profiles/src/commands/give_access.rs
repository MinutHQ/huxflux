use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Caller, Scope, Subject};
use huxflux_store::Tx;

use crate::{
    commands::set_access::save,
    profiles_model::{Access, is_within},
    profiles_queries::{access_of, limits},
    profiles_store,
};

/// For an agent that is being started. Without `wanted`, it gets what applies in its project. One that is started by
/// another agent never gets more than that one has.
pub fn give_access(tx: &mut Tx<'_>, caller: Caller, to: Subject, wanted: Option<Access>) -> Result<()> {
    let scope = Scope::Agent(to.agent);
    let Caller::Agent(giver) = caller else {
        return wanted.map_or(Ok(()), |wanted| save(tx, caller, scope, Some(wanted)));
    };
    let has = access_of(tx.connection(), giver)?;
    let gets = wanted.map_or_else(|| access_of(tx.connection(), to), Ok)?;
    let is_allowed = is_within(&limits(tx.connection(), gets)?, &limits(tx.connection(), has)?);
    match (is_allowed, wanted) {
        // Not saved, so that it follows when the user changes the project.
        (true, None) => Ok(()),
        (true, Some(_)) => save(tx, caller, scope, wanted),
        (false, None) => save(tx, caller, scope, Some(has)),
        (false, Some(_)) => Err(Error::denied(
            "more_access",
            "An agent can't give another one more access than it has itself.",
        )),
    }
}

/// For a copy of an agent, in the same project.
pub fn copy_access(tx: &mut Tx<'_>, caller: Caller, from: AgentId, to: AgentId) -> Result<()> {
    let chosen = profiles_store::access(tx.connection(), Scope::Agent(from))?;
    save(tx, caller, Scope::Agent(to), chosen)
}
