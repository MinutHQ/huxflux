use huxflux_kernel::{Error, GrantId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{
    policy_levels::Action,
    policy_model::{Evidence, Grant, Subject, Terms, check_evidence},
    policy_queries::level_for,
    policy_store,
};

/// Records what the user allowed in conversation. `evidence` must come from the hub's own copy of the message.
pub fn record_grant(
    tx: &mut Tx<'_>,
    subject: Subject,
    action: Action,
    terms: Terms,
    evidence: &Evidence,
) -> Result<Grant> {
    let now = tx.now();
    let earlier = policy_store::grant_from_message(tx.connection(), subject.agent, action, evidence.message)?;
    if let Some(earlier) = earlier {
        // An agent that didn't get our reply may send the same thing again.
        return if earlier.is_active(now) && earlier.project == subject.project && earlier.terms == terms {
            Ok(earlier)
        } else {
            Err(Error::denied("message_already_used", "That message already gave this permission once."))
        };
    }
    let level = level_for(tx.connection(), subject, action)?;
    let last_taken_back = policy_store::last_taken_back(tx.connection(), subject.agent, action)?;
    check_evidence(subject, level, evidence, &terms, last_taken_back, now)?;

    let grant = Grant {
        id: GrantId::generate(),
        agent: subject.agent,
        project: subject.project,
        action,
        message: evidence.message,
        terms,
        created_at_ms: now.as_millisecond(),
        ended_at_ms: None,
    };
    policy_store::insert_grant(tx.connection(), &grant)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", subject.agent),
        kind: "grant.recorded",
        actor: Some(subject.agent.to_string()),
        data: serde_json::to_value(&grant)?,
    })?;
    Ok(grant)
}
