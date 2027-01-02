use huxflux_access::{check_not_muted, rights};
use huxflux_kernel::{Error, RequestId, Result};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{ANSWER, GiveAnswer};
use huxflux_store::{NewEvent, Tx};
use serde_json::Value;

use crate::{
    agents_callers::is_started_by, agents_connections::check_answer, agents_events::AgentEvent,
    agents_flow::change_turn, agents_model::agent_not_found, agents_store, agents_turn::Change,
};

/// The user can answer everything. An outside agent answers for its own workers, and allows something only if it may.
pub fn answer_question(tx: &mut Tx<'_>, caller: Caller, id: RequestId, answer: Value) -> Result<()> {
    let not_found = || Error::not_found("question_not_found", "There is no such question.");
    let question = agents_store::question(tx.connection(), id)?.ok_or_else(not_found)?;
    let turn = agents_store::turn(tx.connection(), question.turn)?.ok_or_else(not_found)?;
    let agent = agents_store::agent(tx.connection(), turn.agent)?.ok_or_else(agent_not_found)?;
    match caller {
        Caller::Outside(id) if is_started_by(&agent, id) => {
            check_not_muted(tx.connection(), id, Some(agent.id))?;
            check_answer(&question.content, &answer, rights(tx.connection(), id)?.answers_permissions)?;
        }
        // As if it didn't exist, so that nothing is given away.
        Caller::Outside(_) => return Err(not_found()),
        _ => caller.require_user()?,
    }
    match question.answer {
        Some(given) if given == answer => return Ok(()),
        Some(_) => return Err(Error::conflict("already_answered", "This question has another answer.")),
        None => check_form(&question.content, &answer)?,
    }
    agents_store::save_answer(tx.connection(), id, &answer)?;
    let give = GiveAnswer { turn: turn.id, question: id, answer };
    send_command(tx, agent.machine, ANSWER, serde_json::to_value(give)?)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        Some(caller.name()),
        &AgentEvent::QuestionAnswered { id },
    )?)?;
    let more_open = !agents_store::open_questions(tx.connection(), turn.id)?.is_empty();
    change_turn(tx, &turn, Change::Answered { more_open }, None)
}

/// The machine refuses any other answer too, but then the question is closed and the agent waits forever.
fn check_form(content: &Value, answer: &Value) -> Result<()> {
    let wrong = |text: &str| Err(Error::invalid("invalid_answer", text));
    match content.get("kind").and_then(Value::as_str) {
        Some("permission") => {
            let chosen = answer.get("choice").filter(|choice| choice.is_string());
            let choices = content.get("choices").and_then(Value::as_array);
            let is_one = choices.into_iter().flatten().any(|one| one.get("optionId") == chosen);
            if chosen.is_some() && is_one {
                return Ok(());
            }
            wrong("Answer with the `optionId` of one of the choices, as `{\"choice\": \"…\"}`.")
        }
        Some("form") => match answer.get("content") {
            Some(Value::Object(_) | Value::Null) => Ok(()),
            _ => {
                wrong("Answer with the fields of the form, as `{\"content\": {…}}`, or with null to decline.")
            }
        },
        _ => Ok(()),
    }
}
