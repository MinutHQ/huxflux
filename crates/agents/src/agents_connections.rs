//! What an outside agent's work may use. Checked where agents start, so also what its agents start stays within it.

use huxflux_access::{check_not_muted, rights};
use huxflux_kernel::{AgentId, ConnectionId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tools::{Role, role};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    agents_flow::go_on,
    agents_limits::{Tokens, has_work},
    agents_limits_store,
    agents_model::{AgentRecord, NewAgent},
    agents_store,
};

/// Whose work this caller does, if it is an outside agent's.
pub(crate) fn works_for(connection: &Connection, caller: Caller) -> Result<Option<ConnectionId>> {
    Ok(match caller {
        Caller::User => None,
        Caller::Agent(subject) => {
            agents_store::agent(connection, subject.agent)?.and_then(|one| one.connection)
        }
        Caller::Outside(id) => Some(id),
    })
}

pub(crate) fn check_new(
    connection: &Connection,
    id: ConnectionId,
    caller: Caller,
    new: &NewAgent,
) -> Result<()> {
    let rights = rights(connection, id)?;
    rights.check_repository(new.repository)?;
    rights.check_place(new.machine, &new.harness)?;
    if caller == Caller::Outside(id) {
        check_not_muted(connection, id, None)?;
    }
    if matches!(caller, Caller::Outside(_)) && (new.access.is_some() || new.project.is_some()) {
        let text = "You can't choose what a worker can reach, or put it into a project.";
        return Err(Error::denied("not_yours_to_choose", text));
    }
    check_work(connection, id, caller, None)
}

/// Call this in the transaction that gives work to `agent`, or to a new one. Others can't get in between.
pub(crate) fn check_work(
    connection: &Connection,
    id: ConnectionId,
    caller: Caller,
    agent: Option<AgentId>,
) -> Result<()> {
    let rights = rights(connection, id)?;
    if tokens_of_connection(connection, id)?.new >= rights.tokens {
        return Err(Error::conflict("tokens_used_up", "All tokens that the user gave for this are used up."));
    }
    let mut busy = 0;
    for one in agents_store::agents_of(connection, id)? {
        let role = role(connection, one)?.0;
        // A leader has to be able to start workers while it works itself.
        let counts = role != Role::Leader || matches!(caller, Caller::Outside(_));
        if counts && has_work(connection, one, role)? {
            if Some(one) == agent {
                return Ok(());
            }
            busy += 1;
        }
    }
    if busy < rights.workers {
        return Ok(());
    }
    let text =
        format!("At most {} of your workers can work at once. Wait until one has finished.", rights.workers);
    Err(Error::conflict("workers_busy", text))
}

/// Everything that was started for this outside agent, also by its agents.
pub fn agents_of(connection: &Connection, id: ConnectionId) -> Result<Vec<AgentId>> {
    agents_store::agents_of(connection, id)
}

/// Whether an outside agent may give this answer to one of its workers.
///
/// A form asks for information. Permission is the user's to give, unless the user has passed that on.
pub(crate) fn check_answer(content: &Value, answer: &Value, answers_permissions: bool) -> Result<()> {
    let of = |value: &Value, field: &str| value.get(field).and_then(Value::as_str).map(ToOwned::to_owned);
    if of(content, "kind").as_deref() == Some("form") {
        return Ok(());
    }
    if of(content, "kind").as_deref() != Some("permission") || !answers_permissions {
        return Err(Error::denied("user_only", "Only the user can answer this."));
    }
    let choices = content.get("choices").and_then(Value::as_array);
    let chosen = answer.get("choice");
    let chosen = choices.into_iter().flatten().find(|one| chosen.is_some() && one.get("optionId") == chosen);
    match chosen.and_then(|one| of(one, "kind")).as_deref() {
        Some("allow_once" | "reject_once" | "reject_always") => Ok(()),
        _ => Err(Error::denied("only_once", "You can allow this only once, not from now on.")),
    }
}

/// By everything that was started for this outside agent, also by its agents.
pub fn tokens_of_connection(connection: &Connection, id: ConnectionId) -> Result<Tokens> {
    agents_limits_store::tokens_of_connection(connection, id)
}

/// Its agents may have waited for more tokens.
pub fn go_on_for(tx: &mut Tx<'_>, id: ConnectionId) -> Result<()> {
    for agent in agents_store::agents_of(tx.connection(), id)? {
        go_on(tx, agent)?;
    }
    Ok(())
}

pub(crate) fn is_out_of_tokens(connection: &Connection, agent: AgentId) -> Result<bool> {
    let Some(AgentRecord { connection: Some(id), .. }) = agents_store::agent(connection, agent)? else {
        return Ok(false);
    };
    // Once it was removed, only the user can go on with its agents, and nothing holds the user up.
    let Ok(rights) = rights(connection, id) else { return Ok(false) };
    Ok(tokens_of_connection(connection, id)?.new >= rights.tokens)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn permission_is_the_users_unless_it_was_passed_on() {
        let choice = |id, kind| json!({ "optionId": id, "kind": kind });
        let choices = [choice("a", "allow_once"), choice("b", "allow_always"), choice("c", "reject_once")];
        let permission = json!({ "kind": "permission", "choices": choices });
        for (content, answer, passed_on, expected) in [
            (&json!({ "kind": "form" }), json!({ "action": "accept" }), false, Ok(())),
            (&permission, json!({ "choice": "a" }), false, Err("user_only")),
            (&permission, json!({ "choice": "c" }), false, Err("user_only")),
            (&permission, json!({ "choice": "a" }), true, Ok(())),
            (&permission, json!({ "choice": "c" }), true, Ok(())),
            (&permission, json!({ "choice": "b" }), true, Err("only_once")),
            (&permission, json!({ "choice": "z" }), true, Err("only_once")),
            (&permission, json!({}), true, Err("only_once")),
            (&json!({ "text": "Which one?" }), json!("a"), true, Err("user_only")),
        ] {
            let result = check_answer(content, &answer, passed_on).map_err(|error| error.code());
            assert_eq!(result, expected, "{content} {answer} {passed_on}");
        }
    }
}
