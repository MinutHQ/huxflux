//! Commands and skills of the harness, such as `/review`. Only the user can run one.

use std::borrow::Cow;

use huxflux_kernel::{AgentId, Error, Result, command_word, runs_command, why_left_out};
use huxflux_policy::Caller;
use huxflux_protocol::{AgentCommands, CommandSource, Failure, OfferedCommand};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::workspace;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    agents_commands_store::{self, Place, Seen},
    agents_entry_store,
    agents_events::AgentEvent,
    agents_harness_store,
    agents_model::{AgentRecord, Message, NewMessage, agent_not_found},
    agents_store, agents_usage_store,
};

/// What a message can start with, after a slash. It may be incomplete, so an app shows it as a help and not as all
/// there is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Commands {
    pub harness: String,
    /// Missing if nothing is known yet.
    pub from: Option<CommandsFrom>,
    /// When the harness last listed them, in Unix milliseconds. Files that define commands can have changed since.
    pub seen_at_ms: Option<i64>,
    pub commands: Vec<OfferedCommand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandsFrom {
    /// This agent's own program.
    Agent,
    /// Another agent with the same harness, machine and repository. Its branch can have others.
    SameRepository,
    /// Another agent with the same harness and machine. Those of its repository are left out, as far as they are known.
    SameMachine,
}

/// Whether the text runs a command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AsCommand {
    /// It is only text, whatever it starts with.
    #[default]
    Never,
    /// If it starts with one of the commands that are known here.
    IfKnown,
    /// It must run one. If the agent doesn't have it then, the turn fails and nothing is sent.
    Always,
}

impl AsCommand {
    /// For what the user writes. What Huxflux words itself is always text.
    pub(crate) const fn if_known() -> Self {
        Self::IfKnown
    }
}

/// For an agent that has started, its own. Otherwise those that it probably gets.
pub fn commands(connection: &Connection, id: AgentId) -> Result<Commands> {
    let agent = agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    match agents_commands_store::of_agent(connection, id, &agent.harness)? {
        Some(own) => Ok(found(&agent.harness, CommandsFrom::Agent, own)),
        None => expected(connection, place_of(connection, &agent)?),
    }
}

pub(crate) fn place_of<'a>(connection: &Connection, agent: &'a AgentRecord) -> Result<Place<'a>> {
    let repository = workspace(connection, agent.workspace)?.and_then(|workspace| workspace.repository);
    Ok(Place { machine: agent.machine, harness: &agent.harness, repository })
}

/// For an agent that doesn't exist yet. Nothing is started to find out, because that would run hooks and need a login.
pub(crate) fn expected(connection: &Connection, place: Place<'_>) -> Result<Commands> {
    if let Some(seen) = agents_commands_store::of_place(connection, place)? {
        return Ok(found(place.harness, CommandsFrom::SameRepository, seen));
    }
    if let Some(mut seen) = agents_commands_store::of_machine(connection, place)? {
        seen.commands.retain(|command| command.source != Some(CommandSource::Repository));
        return Ok(found(place.harness, CommandsFrom::SameMachine, seen));
    }
    Ok(Commands { harness: place.harness.into(), from: None, seen_at_ms: None, commands: Vec::new() })
}

fn found(harness: &str, from: CommandsFrom, Seen { commands, at_ms }: Seen) -> Commands {
    Commands { harness: harness.into(), from: Some(from), seen_at_ms: Some(at_ms), commands }
}

pub(crate) fn listed(tx: &mut Tx<'_>, machine: huxflux_kernel::MachineId, now: &AgentCommands) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), now.agent)?.filter(|agent| agent.machine == machine);
    let agent = agent.ok_or_else(agent_not_found)?;
    let place = Place { harness: &now.harness, ..place_of(tx.connection(), &agent)? };
    let now_ms = tx.now().as_millisecond();
    if !agents_commands_store::save(tx.connection(), agent.id, place, &now.commands, now_ms)? {
        return Ok(());
    }
    // The list can be long, so apps load it when they need it.
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        None,
        &AgentEvent::CommandsChanged { harness: now.harness.clone() },
    )?)
}

/// Decides once, when the message is sent, so that nothing which happens later can turn a text into a command.
pub(crate) fn is_command(
    caller: Caller,
    new: &NewMessage,
    known: impl FnOnce() -> Result<Commands>,
) -> Result<bool> {
    match new.command {
        AsCommand::Never => Ok(false),
        // Others could get around their own limits with it.
        _ if caller != Caller::User => Ok(false),
        AsCommand::IfKnown if command_word(&new.text).is_none() => Ok(false),
        AsCommand::IfKnown => {
            Ok(known()?.commands.iter().any(|command| runs_command(&new.text, &command.name)))
        }
        AsCommand::Always => {
            let name = command_word(&new.text).ok_or_else(|| {
                Error::invalid("not_a_command", "A command starts with a slash and its name.")
            })?;
            match why_left_out(name) {
                Some(why) => Err(Error::denied("command_left_out", why)),
                None => Ok(true),
            }
        }
    }
}

/// Nothing may come before a command, so it can't bring what the harness missed of the conversation.
pub(crate) fn too_early(
    connection: &Connection,
    agent: &AgentRecord,
    message: &Message,
) -> Result<Option<Failure>> {
    if !message.command {
        return Ok(None);
    }
    let known = agents_harness_store::session(connection, agent.id, &agent.seat())?.opened();
    let newest = agents_entry_store::newest(connection, agent.id, Some(message.id))?;
    Ok(known.needs_handover(newest).then(|| Failure {
        code: "command_too_early".into(),
        message:
            "The agent hasn't read the earlier conversation yet, and nothing can come before a command. \
                  Send another message first."
                .into(),
    }))
}

/// The same, but already when it is sent, as long as nothing else comes before it.
pub(crate) fn check_not_too_early(
    connection: &Connection,
    agent: &AgentRecord,
    message: &Message,
) -> Result<()> {
    if agents_store::active_turn(connection, agent.id)?.is_some()
        || agents_store::next_in_queue(connection, agent.id)?.is_some()
        || agents_usage_store::limit(connection, agent.id)?.is_some()
    {
        return Ok(());
    }
    match too_early(connection, agent, message)? {
        Some(Failure { message, .. }) => Err(Error::conflict("command_too_early", message)),
        None => Ok(()),
    }
}

/// What it says about the work, such as "Code review the login" for `/code-review the login`.
pub(crate) fn as_words(text: &str) -> Cow<'_, str> {
    let Some(name) = command_word(text) else { return text.into() };
    // Those of plugins and servers are `plugin:name`.
    let last = name.rsplit(':').next().unwrap_or(name);
    let words = last.replace(['-', '_', '$'], " ");
    let mut letters = words.trim().chars();
    let first: String = letters.next().into_iter().flat_map(char::to_uppercase).collect();
    let rest = text.trim_start().get(1 + name.len()..).unwrap_or_default();
    format!("{first}{} {}", letters.as_str(), rest.trim()).trim().to_owned().into()
}

/// Whether there is only the command, which says little about the work.
pub(crate) fn is_bare(text: &str) -> bool {
    text.split_whitespace().nth(1).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_becomes_words() {
        for (text, words) in [
            ("/review", "Review"),
            (" /code-review the login\npage ", "Code review the login\npage"),
            ("/plugin:make_it x", "Make it x"),
            ("/$pdf", "Pdf"),
            ("/überprüfe", "Überprüfe"),
            ("/-", ""),
            ("/", "/"),
            ("no command", "no command"),
        ] {
            assert_eq!(as_words(text), words, "{text:?}");
        }
        assert!(is_bare("/review ") && !is_bare("/review it"));
    }

    #[test]
    fn only_the_user_runs_commands() {
        let known = || {
            Ok(Commands {
                harness: "h".into(),
                from: None,
                seen_at_ms: None,
                commands: vec![OfferedCommand {
                    name: "review".into(),
                    description: String::new(),
                    hint: None,
                    source: None,
                    is_skill: false,
                }],
            })
        };
        let new = |text: &str, command| NewMessage { text: text.into(), command, ..NewMessage::default() };
        let decide = |caller, text, command| {
            is_command(caller, &new(text, command), known).map_err(|error| error.code())
        };
        let outside = Caller::Outside(huxflux_kernel::ConnectionId::generate());
        for how in [AsCommand::Never, AsCommand::IfKnown, AsCommand::Always] {
            assert_eq!(decide(outside, "/review", how), Ok(false));
            assert_eq!(decide(Caller::User, "/review it", how), Ok(how != AsCommand::Never));
        }
        for text in ["/reviews", "/home/me/review", "review", "/ review", ""] {
            assert_eq!(decide(Caller::User, text, AsCommand::IfKnown), Ok(false), "{text:?}");
        }
        assert_eq!(
            decide(Caller::User, "/new-one", AsCommand::Always),
            Ok(true),
            "the agent decides when it runs"
        );
        assert_eq!(decide(Caller::User, "review", AsCommand::Always), Err("not_a_command"));
        assert_eq!(decide(Caller::User, "/logout", AsCommand::Always), Err("command_left_out"));
        assert_eq!(decide(Caller::User, "/logout is broken", AsCommand::IfKnown), Ok(false));
    }
}
