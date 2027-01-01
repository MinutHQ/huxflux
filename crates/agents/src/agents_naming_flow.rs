//! When names change. Every moment is fixed here, so it never depends on an agent remembering it.

use std::borrow::Cow;

use huxflux_kernel::{AgentId, CommandId, MachineId, Result, command_word};
use huxflux_machines::{AccountPlace, default_account, send_command};
use huxflux_policy::Caller;
use huxflux_protocol::{ASK, AgentTitle, Answered, Ask, COMMAND_DONE, Failure, Limits, RunnerEvent};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::rename_line;

use crate::{
    agents_access::reach,
    agents_commands::{as_words, is_bare},
    agents_events::AgentEvent,
    agents_model::{AgentRecord, Message, Turn, agent_not_found},
    agents_names::{line_name, name_of},
    agents_naming::{NameSource, NamedBy, Suggestion, may_ask, question, suggestion},
    agents_naming_store::{self, naming},
    agents_store,
    agents_turn::TurnState,
};

pub(crate) fn first_message(tx: &mut Tx<'_>, agent: &AgentRecord, message: &Message) -> Result<()> {
    let is_first = agents_naming_store::is_first(tx.connection(), message)?;
    if is_first { ask(tx, agent, message, None) } else { Ok(()) }
}

pub(crate) fn turn_ended(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    if turn.state != TurnState::Finished {
        return Ok(());
    }
    let connection = tx.connection();
    // Without an instruction, it went on with the same work.
    let Some(id) = agents_naming_store::last_instruction(connection, turn.agent, Some(turn.id))? else {
        return Ok(());
    };
    let agent = agents_store::agent(connection, turn.agent)?.ok_or_else(agent_not_found)?;
    let Some(message) = agents_store::message(connection, id)? else { return Ok(()) };
    let reply = agents_naming_store::reply_in(connection, turn.id)?;
    ask(tx, &agent, &message, reply.as_deref())
}

/// A request of its own, so the agent's conversation and its cache stay as they are.
fn ask(tx: &mut Tx<'_>, agent: &AgentRecord, message: &Message, reply: Option<&str>) -> Result<()> {
    let naming = naming(tx.connection())?;
    let used = agents_naming_store::used(tx.connection(), agent.id)?;
    if agent.name_source == NameSource::User || !may_ask(&naming, &used) {
        return Ok(());
    }
    // Nobody knows what a ticket or a file is about before the agent has read it.
    let text = said(message);
    let (_, source) = name_of(&text, &[]);
    let says_little = text.trim().is_empty() || (message.command && is_bare(&message.text));
    if reply.is_none() && (source == NameSource::Ticket || says_little) {
        return Ok(());
    }
    let harness = naming.harness.unwrap_or_else(|| agent.harness.clone());
    let account = if harness == agent.harness {
        agent.account
    } else {
        default_account(tx.connection(), agent.machine, &harness, AccountPlace::default())?
    };
    let question = Ask {
        harness,
        account,
        model: naming.model,
        text: question(&agent.name, &text, reply),
        // It only has to answer.
        limits: Limits { credentials: Vec::new(), readable: Vec::new(), ..reach(tx.connection(), agent.id)? },
    };
    let command = send_command(tx, agent.machine, ASK, serde_json::to_value(question)?)?;
    agents_naming_store::add_request(tx.connection(), agent.id, command)
}

/// What a message says about the work. Nobody calls their work "/review".
fn said(message: &Message) -> Cow<'_, str> {
    if message.command { as_words(&message.text) } else { message.text.as_str().into() }
}

/// False if this command didn't ask for a name.
pub(crate) fn answered(
    tx: &mut Tx<'_>,
    machine: MachineId,
    command: CommandId,
    event: &RunnerEvent,
) -> Result<bool> {
    let Some((id, is_last)) = agents_naming_store::asked_by(tx.connection(), machine, command)? else {
        return Ok(false);
    };
    if event.kind != COMMAND_DONE {
        let failure: Failure = event.content()?;
        agents_naming_store::save_result(tx.connection(), command, 0, Some(&failure))?;
        return Ok(true);
    }
    let answer: Answered = event.content()?;
    let suggestion = suggestion(&answer.text);
    let failure = (suggestion == Suggestion::Unusable).then(|| Failure {
        code: "no_name".into(),
        message: "The model answered with something that is not a name.".into(),
    });
    let tokens = answer.tokens.unwrap_or_default();
    agents_naming_store::save_result(tx.connection(), command, tokens, failure.as_ref())?;
    if let Suggestion::Name(name) = suggestion
        && is_last
        && naming(tx.connection())?.by == NamedBy::Model
    {
        suggest(tx, id, name, NameSource::Model)?;
    }
    Ok(true)
}

pub(crate) fn titled(tx: &mut Tx<'_>, machine: MachineId, titled: &AgentTitle) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), titled.agent)?;
    if agent.is_none_or(|agent| agent.machine != machine) {
        return Err(agent_not_found());
    }
    // Some harnesses use the first message as it is, with its links.
    let is_command = command_word(&titled.title).is_some_and(|word| !word.contains('/'));
    let title = if is_command { as_words(&titled.title) } else { titled.title.as_str().into() };
    let (name, source) = name_of(&title, &[]);
    if naming(tx.connection())?.by != NamedBy::Harness || source == NameSource::Ticket {
        return Ok(());
    }
    suggest(tx, titled.agent, name, NameSource::Harness)
}

/// The user's own name wins, however late a suggestion comes.
fn suggest(tx: &mut Tx<'_>, id: AgentId, name: String, source: NameSource) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    if agent.name_source == NameSource::User { Ok(()) } else { rename(tx, agent, name, source, None) }
}

pub(crate) fn rename(
    tx: &mut Tx<'_>,
    agent: AgentRecord,
    name: String,
    name_source: NameSource,
    by: Option<Caller>,
) -> Result<()> {
    if (&agent.name, agent.name_source) == (&name, name_source) {
        return Ok(());
    }
    agents_naming_store::save_name(tx.connection(), agent.id, &name, name_source)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        by.map(Caller::name),
        &AgentEvent::Renamed { name: name.clone(), name_source },
    )?)?;
    name_line(tx, &AgentRecord { name, name_source, ..agent })
}

/// After the user's own name. It starts again from the last message.
pub(crate) fn name_automatically(tx: &mut Tx<'_>, agent: AgentRecord, by: Caller) -> Result<()> {
    if agent.name_source != NameSource::User {
        return Ok(());
    }
    let last = agents_naming_store::last_instruction(tx.connection(), agent.id, None)?;
    let message = last.map(|id| agents_store::message(tx.connection(), id)).transpose()?.flatten();
    let Some(message) = message else {
        let name = agent.name.clone();
        return rename(tx, agent, name, NameSource::Task, Some(by));
    };
    let files: Vec<_> = message.files.iter().map(|file| file.name.as_str()).collect();
    let (name, source) = name_of(&said(&message), &files);
    let id = agent.id;
    rename(tx, agent, name, source, Some(by))?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let reply = message.turn.map(|turn| agents_naming_store::reply_in(tx.connection(), turn)).transpose()?;
    ask(tx, &agent, &message, reply.flatten().as_deref())
}

/// Lines wait for a name that says what the work is about, because they get only one.
pub(crate) fn name_line(tx: &mut Tx<'_>, agent: &AgentRecord) -> Result<()> {
    if matches!(agent.name_source, NameSource::Message | NameSource::Ticket | NameSource::Task) {
        return Ok(());
    }
    let line = line_name(&naming(tx.connection())?.line_prefix, &agent.name, "");
    rename_line(tx, agent.workspace, &line)
}
