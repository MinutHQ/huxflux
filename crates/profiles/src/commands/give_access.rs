use huxflux_kernel::{AgentId, Result};
use huxflux_policy::{Caller, Scope, Subject};
use huxflux_protocol::{AccessLevel, Browser};
use huxflux_store::Tx;

use crate::{
    commands::set_access::save,
    profiles_model::{Access, excess},
    profiles_queries::{access_of, limits, more_access},
    profiles_store,
};

/// For an agent that is being started. Without `wanted`, it gets what applies in its project. One that is started by
/// another agent never gets more than that one has, nor more than the project says if nobody chose.
pub fn give_access(tx: &mut Tx<'_>, caller: Caller, to: Subject, wanted: Option<Access>) -> Result<()> {
    let scope = Scope::Agent(to.agent);
    let Caller::Agent(giver) = caller else {
        return wanted.map_or(Ok(()), |wanted| save(tx, caller, scope, Some(wanted)));
    };
    let has = access_of(tx.connection(), giver)?;
    let gets = wanted.map_or_else(|| access_of(tx.connection(), to), Ok)?;
    let (of_giver, most) = (limits(tx.connection(), has)?, limits(tx.connection(), gets)?);
    let Some(why) = excess(&most, &of_giver) else {
        // Without a choice nothing is saved, so that it follows when the user changes the project.
        return wanted.map_or(Ok(()), |wanted| save(tx, caller, scope, Some(wanted)));
    };
    if wanted.is_some() {
        return Err(more_access(why));
    }
    let has = Access { browser: has.browser.min(Browser::Own), ..has };
    let in_same_place = Access { runs_in: has.runs_in, browser: has.browser.min(gets.browser), ..gets };
    let limited = Access { level: AccessLevel::Limited, browser: in_same_place.browser, ..gets };
    for less in [has, in_same_place, limited] {
        let limits = limits(tx.connection(), less)?;
        if excess(&limits, &of_giver).is_none() && excess(&limits, &most).is_none() {
            return save(tx, caller, scope, Some(less));
        }
    }
    Err(more_access(why))
}

/// For a copy of an agent, in the same project. The user's Chrome was given to one worker, and not to its copies.
pub fn copy_access(tx: &mut Tx<'_>, caller: Caller, from: AgentId, to: AgentId) -> Result<()> {
    let mut chosen = profiles_store::access(tx.connection(), Scope::Agent(from))?;
    if let Some(access) = &mut chosen {
        access.browser = access.browser.min(Browser::Own);
    }
    save(tx, caller, Scope::Agent(to), chosen)
}
