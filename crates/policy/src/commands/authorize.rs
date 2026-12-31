use huxflux_kernel::{RequestId, Result};
use huxflux_store::{NewEvent, Tx, next_seq};

use crate::{
    policy_levels::Action,
    policy_model::{Attempt, Caller, Decision, Request, RequestState, Subject, Verdict, decide},
    policy_queries::level_for,
    policy_store,
};

/// Call this in the same transaction as the action itself: it uses up approvals and single-use grants.
pub fn authorize(tx: &mut Tx<'_>, caller: Caller, attempt: Attempt) -> Result<Decision> {
    let subject = match caller {
        Caller::User => return Ok(Decision::Allowed),
        Caller::Agent(subject) => subject,
        Caller::Outside(_) => return Ok(for_outside(attempt.action)),
    };
    let now = tx.now();
    let level = level_for(tx.connection(), subject, attempt.action)?;
    let request = policy_store::open_request(tx.connection(), subject, attempt.action, &attempt.target)?;
    let mut grants = policy_store::open_grants(tx.connection(), Some(attempt.action))?;
    grants.retain(|grant| grant.agent == subject.agent && grant.project == subject.project);

    let state = request.as_ref().map(|request| request.state);
    let decision = match decide(level, state, &grants, &attempt.passed_gates, now) {
        Verdict::Allowed { by } => {
            if let Some(grant) = by.filter(|grant| grant.terms.once) {
                policy_store::end_grant(tx.connection(), grant.id, policy_store::End::Used, now)?;
            }
            Decision::Allowed
        }
        Verdict::Denied => Decision::Denied,
        Verdict::Declined => Decision::Declined,
        Verdict::WaitForGates(gates) => return Ok(Decision::WaitingForGates(gates)),
        Verdict::AskUser => {
            let id = match request {
                Some(request) => request.id,
                None => ask(tx, subject, attempt)?,
            };
            return Ok(Decision::WaitingForUser(id));
        }
    };
    // An answer counts once, and nobody is asked about something that is settled.
    if let Some(request) = request {
        policy_store::save_request_state(tx.connection(), request.id, RequestState::Closed)?;
        if request.state == RequestState::Waiting {
            tx.publish(NewEvent {
                topic: format!("agent:{}", subject.agent),
                kind: "approval.closed",
                actor: None,
                data: serde_json::json!({ "id": request.id }),
            })?;
        }
    }
    Ok(decision)
}

/// Where and how much is up to the rights of its connection, which the actions themselves check. The user is never
/// asked about anything else.
const fn for_outside(action: Action) -> Decision {
    match action {
        Action::StartWorker | Action::StartProject => Decision::Allowed,
        _ => Decision::Denied,
    }
}

fn ask(tx: &mut Tx<'_>, subject: Subject, attempt: Attempt) -> Result<RequestId> {
    let Attempt { action, target, summary, .. } = attempt;
    let request = Request {
        id: RequestId::generate(),
        agent: subject.agent,
        project: subject.project,
        action,
        target,
        summary,
        state: RequestState::Waiting,
        created_at_ms: tx.now().as_millisecond(),
        seq: next_seq(tx.connection())?,
    };
    policy_store::insert_request(tx.connection(), &request)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", subject.agent),
        kind: "approval.requested",
        actor: Some(subject.agent.to_string()),
        data: serde_json::to_value(&request)?,
    })?;
    Ok(request.id)
}
