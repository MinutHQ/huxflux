use huxflux_kernel::{Error, GrantId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{
    policy_model::{Caller, Grant},
    policy_store,
};

/// Takes a grant back. The user can do this to any, an agent only to its own.
pub fn revoke_grant(tx: &mut Tx<'_>, caller: Caller, id: GrantId) -> Result<()> {
    let grant = policy_store::grant(tx.connection(), id)?
        .filter(|grant| match caller {
            Caller::User => true,
            Caller::Agent(subject) => subject.agent == grant.agent,
        })
        .ok_or_else(|| Error::not_found("grant_not_found", "There is no such grant."))?;
    if grant.ended_at_ms.is_some() {
        return Ok(());
    }
    end_and_publish(tx, caller, &grant)
}

pub(crate) fn end_and_publish(tx: &mut Tx<'_>, caller: Caller, grant: &Grant) -> Result<()> {
    let now = tx.now();
    policy_store::end_grant(tx.connection(), grant.id, policy_store::End::TakenBack, now)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", grant.agent),
        kind: "grant.revoked",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": grant.id, "action": grant.action }),
    })
}
