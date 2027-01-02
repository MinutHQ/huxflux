use huxflux_files::Files;
use huxflux_kernel::{AgentId, CommandId, Error, MachineId, Result, TurnId};
use huxflux_machines::{Listener, send_command};
use huxflux_policy::Caller;
use huxflux_protocol::{
    AGENT_COMMANDS, AGENT_SETTINGS, AGENT_TITLE, AGENT_TOKEN, AgentSettings, AgentToken, COMMAND_DONE,
    COMMAND_FAILED, FORK_FAILED, Failure, ItemKind, Outcome, RUNNING, RunnerEvent, Running, SESSION_LOST,
    STOP_TURN, StopTurn, TURN_ASKED, TURN_CONTEXT, TURN_CURSOR, TURN_ENDED, TURN_ENTRY, TURN_SAVED,
    TURN_TEXT, TURN_TOKENS, TURN_WITHDRAWN, TurnAsked, TurnContext, TurnCursor, TurnEnded, TurnEntry,
    TurnSaved, TurnStarted, TurnText, TurnTokens, TurnWithdrawn,
};
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{role, save_token};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    agents_commands::listed,
    agents_doing::doing,
    agents_doing_store::save_doing,
    agents_entry_store,
    agents_events::AgentEvent,
    agents_files::{fetched, store_images},
    agents_flow::{change_turn, deliver, publish_entry, start_anew, start_next, workspace_changed},
    agents_harness_store,
    agents_limits::Tokens,
    agents_limits_store,
    agents_model::{Question, Turn, agent_not_found},
    agents_naming_flow::{answered, titled},
    agents_offered::choices,
    agents_sessions::HarnessSession,
    agents_store,
    agents_turn::{Change, TurnState},
    agents_usage::USAGE_LIMIT,
    agents_usage_flow::turn_failed,
    agents_versions_flow::files_changed,
    agents_versions_store,
};

/// Handles everything runners report about workspaces and agents.
pub struct AgentsListener {
    files: Files,
}

impl AgentsListener {
    /// Images from agents are stored in `files`.
    pub fn new(files: Files) -> Self {
        Self { files }
    }
}

impl Listener for AgentsListener {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        if let Some(workspace) = huxflux_workspaces::react(tx, machine, event)? {
            return workspace_changed(tx, &workspace);
        }
        match (event.kind.as_str(), event.command) {
            (COMMAND_DONE | COMMAND_FAILED, Some(command)) => command_ended(tx, machine, command, event),
            (TURN_ENTRY, _) => add_entry(tx, machine, &self.files, event.content()?),
            (TURN_TEXT, _) => add_text(tx, machine, event.content()?),
            (TURN_WITHDRAWN, _) => withdrawn(tx, machine, &event.content()?),
            (TURN_ASKED, _) => asked(tx, machine, event.content()?),
            (TURN_TOKENS, _) => tokens_used(tx, machine, &event.content()?),
            (TURN_ENDED, _) => ended(tx, machine, event.content()?),
            (AGENT_SETTINGS, _) => offered(tx, machine, &event.content()?),
            (AGENT_COMMANDS, _) => listed(tx, machine, &event.content()?),
            (TURN_CONTEXT, _) => context(tx, machine, &event.content()?),
            (TURN_SAVED, _) => saved(tx, machine, event.content()?),
            (TURN_CURSOR, _) => at_its_end(tx, machine, &event.content()?),
            (AGENT_TITLE, _) => titled(tx, machine, &event.content()?),
            (AGENT_TOKEN, _) => token(tx, machine, &event.content()?),
            (RUNNING, _) => compare(tx, machine, &event.content()?),
            _ => Ok(()),
        }
    }
}

fn command_ended(tx: &mut Tx<'_>, machine: MachineId, command: CommandId, event: &RunnerEvent) -> Result<()> {
    let done = event.kind == COMMAND_DONE;
    if let Some(turn) = agents_store::turn_started_by(tx.connection(), machine, command)? {
        if turn.state.has_ended() {
            return Ok(());
        }
        if done {
            return started(tx, &turn, &event.content()?);
        }
        let failure: Failure = event.content()?;
        return if [FORK_FAILED, SESSION_LOST].contains(&failure.code.as_str()) {
            start_anew(tx, &turn, failure)
        } else {
            turn_failed(tx, &turn, failure, None)
        };
    }
    if let Some(turn) = agents_store::turn_stopped_by(tx.connection(), machine, command)? {
        // The machine doesn't have this turn, so no end will ever come.
        return if done || turn.state.has_ended() { Ok(()) } else { lost(tx, &turn) };
    }
    if let Some(message) = agents_store::message_sent_by(tx.connection(), machine, command)? {
        if let (true, Some(turn)) = (done, message.turn) {
            return deliver(tx, &message, turn);
        }
        agents_store::return_to_queue(tx.connection(), message.id)?;
        return start_next(tx, message.agent);
    }
    if files_changed(tx, machine, command, event)? || answered(tx, machine, command, event)? {
        return Ok(());
    }
    fetched(tx, machine, command, event).map(drop)
}

fn started(tx: &mut Tx<'_>, turn: &Turn, started: &TurnStarted) -> Result<()> {
    if let Some(session) = &started.session {
        let known = agents_harness_store::session(tx.connection(), turn.agent, &turn.seat())?;
        let known = HarnessSession { session: Some(session.clone()), fork_at: None, ..known };
        agents_harness_store::save_session(tx.connection(), turn.agent, &turn.seat(), &known)?;
    }
    if let Some(message) = agents_store::message(tx.connection(), turn.message)? {
        deliver(tx, &message, turn.id)?;
    }
    change_turn(tx, turn, Change::Confirmed, None)
}

fn add_entry(tx: &mut Tx<'_>, machine: MachineId, files: &Files, mut entry: TurnEntry) -> Result<()> {
    let turn = active(tx, machine, entry.turn)?;
    store_images(tx, files, &mut entry.content, &entry.id.to_string())?;
    let (connection, now_ms) = (tx.connection(), Some(tx.now().as_millisecond()));
    let (place, content) = ((turn.agent, turn.id), Some(&entry.content));
    let is_new = agents_entry_store::add_entry(connection, now_ms, place, entry.id, &entry.kind, content)?;
    if !is_new
        && !agents_entry_store::replace_entry(connection, turn.id, entry.id, &entry.kind, &entry.content)?
    {
        return Err(duplicate());
    }
    let ended_at_ms = if entry.kind == ItemKind::ToolCall.as_str() {
        if let Some(doing) = doing(&entry.content) {
            save_doing(connection, turn.id, entry.id, is_new, &doing)?;
        }
        save_end(connection, &entry, now_ms)?
    } else if entry.kind == ItemKind::Compaction.as_str() {
        save_end(connection, &entry, now_ms)?
    } else {
        None
    };
    if is_new {
        return publish_entry(tx, turn.agent, entry.id);
    }
    let changed = AgentEvent::EntryChanged { entry, ended_at_ms };
    tx.publish(NewEvent::new(format!("agent:{}", turn.agent), None, &changed)?)
}

fn save_end(connection: &Connection, entry: &TurnEntry, now_ms: Option<i64>) -> Result<Option<i64>> {
    let end_ms = now_ms.filter(|_| has_ended(&entry.content));
    agents_entry_store::save_end(connection, entry.id, end_ms)
}

/// There can be new states, so one that nobody knows hasn't ended.
fn has_ended(content: &Value) -> bool {
    content
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| ["completed", "failed", "cancelled"].contains(&status))
}

fn add_text(tx: &mut Tx<'_>, machine: MachineId, more: TurnText) -> Result<()> {
    let turn = active(tx, machine, more.turn)?;
    if !agents_entry_store::add_text(tx.connection(), turn.id, more.id, &more.text)? {
        return Err(Error::not_found("entry_not_found", "This turn has no such text."));
    }
    tx.publish(NewEvent::new(format!("agent:{}", turn.agent), None, &AgentEvent::EntryText(more))?)
}

fn withdrawn(tx: &mut Tx<'_>, machine: MachineId, withdrawn: &TurnWithdrawn) -> Result<()> {
    let turn = active(tx, machine, withdrawn.turn)?;
    let question = agents_store::question(tx.connection(), withdrawn.question)?;
    if question.is_none_or(|question| question.turn != turn.id || question.answer.is_some()) {
        return Ok(());
    }
    agents_store::save_answer(tx.connection(), withdrawn.question, &Value::Null)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", turn.agent),
        None,
        &AgentEvent::QuestionWithdrawn { id: withdrawn.question },
    )?)?;
    if turn.state != TurnState::WaitingForUser {
        return Ok(());
    }
    let more_open = !agents_store::open_questions(tx.connection(), turn.id)?.is_empty();
    change_turn(tx, &turn, Change::Answered { more_open }, None)
}

fn asked(tx: &mut Tx<'_>, machine: MachineId, asked: TurnAsked) -> Result<()> {
    let turn = active(tx, machine, asked.turn)?;
    let question = Question { id: asked.question, turn: turn.id, content: asked.content, answer: None };
    if !agents_store::add_question(tx.connection(), &question)? {
        return Err(duplicate());
    }
    tx.publish(NewEvent::new(format!("agent:{}", turn.agent), None, &AgentEvent::QuestionAsked(question))?)?;
    change_turn(tx, &turn, Change::Asked, None)
}

fn tokens_used(tx: &mut Tx<'_>, machine: MachineId, more: &TurnTokens) -> Result<()> {
    // Also after it has ended. A helper that it left running can still use some.
    let turn = agents_store::turn_on(tx.connection(), machine, more.turn)?.ok_or_else(turn_gone)?;
    let (_, project) = role(tx.connection(), turn.agent)?;
    let used = Tokens { new: more.used.new_tokens(), cached: more.used.cache_read.unwrap_or(0) };
    agents_limits_store::add_tokens(tx.connection(), turn.agent, project, used)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", turn.agent),
        None,
        &AgentEvent::TokensUsed { turn: turn.id, project, new: used.new, cached: used.cached },
    )?)
}

fn ended(tx: &mut Tx<'_>, machine: MachineId, ended: TurnEnded) -> Result<()> {
    let turn = active(tx, machine, ended.turn)?;
    match ended.outcome {
        Outcome::Finished => change_turn(tx, &turn, Change::Finished, None),
        Outcome::Stopped => change_turn(tx, &turn, Change::Stopped, None),
        Outcome::Failed(failure) => turn_failed(tx, &turn, failure, None),
        Outcome::UsageLimit { message, resets_at_ms } => {
            turn_failed(tx, &turn, Failure { code: USAGE_LIMIT.into(), message }, resets_at_ms)
        }
    }
}

fn offered(tx: &mut Tx<'_>, machine: MachineId, now: &AgentSettings) -> Result<()> {
    let before = choices(tx.connection(), machine, &now.harness)?;
    if !agents_harness_store::save_offered(tx.connection(), machine, now.agent, &now.harness, &now.settings)?
    {
        return Ok(());
    }
    settings_changed(tx, now.agent, None)?;
    if choices(tx.connection(), machine, &now.harness)? == before {
        return Ok(());
    }
    let changed = AgentEvent::HarnessSettingsChanged { machine, harness: now.harness.clone() };
    tx.publish(NewEvent::new("harness_settings", None, &changed)?)
}

fn context(tx: &mut Tx<'_>, machine: MachineId, now: &TurnContext) -> Result<()> {
    let turn = active(tx, machine, now.turn)?;
    let known = agents_harness_store::session(tx.connection(), turn.agent, &turn.seat())?;
    let known = HarnessSession { tokens: Some(now.tokens), size: now.size, ..known };
    agents_harness_store::save_session(tx.connection(), turn.agent, &turn.seat(), &known)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", turn.agent),
        None,
        &AgentEvent::ContextChanged { harness: turn.harness, tokens: now.tokens, size: now.size },
    )?)
}

fn saved(tx: &mut Tx<'_>, machine: MachineId, TurnSaved { turn }: TurnSaved) -> Result<()> {
    let turn = active(tx, machine, turn)?;
    agents_versions_store::set_saved(tx.connection(), turn.id)
}

fn at_its_end(tx: &mut Tx<'_>, machine: MachineId, end: &TurnCursor) -> Result<()> {
    let turn = active(tx, machine, end.turn)?;
    agents_versions_store::save_end(tx.connection(), turn.id, &end.cursor)
}

/// Without this check, a machine could act as an agent on another one.
fn token(tx: &mut Tx<'_>, machine: MachineId, token: &AgentToken) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), token.agent)?;
    if agent.is_none_or(|agent| agent.machine != machine) {
        return Err(agent_not_found());
    }
    save_token(tx, token.agent, &token.hash)
}

/// Clients load the settings again. The list can be long, so it isn't in the event.
pub(crate) fn settings_changed(tx: &mut Tx<'_>, agent: AgentId, by: Option<Caller>) -> Result<()> {
    tx.publish(NewEvent::new(
        format!("agent:{agent}"),
        by.map(Caller::name),
        &AgentEvent::SettingsChanged {},
    )?)
}

/// The machine lists what is running. A turn it hasn't confirmed yet may still be on its way there.
fn compare(tx: &mut Tx<'_>, machine: MachineId, running: &Running) -> Result<()> {
    let known = agents_store::active_turns_on(tx.connection(), machine)?;
    for turn in &running.turns {
        if !known.iter().any(|known| known.id == *turn) {
            let stop = serde_json::to_value(StopTurn { turn: *turn })?;
            send_command(tx, machine, STOP_TURN, stop)?;
        }
    }
    for turn in known {
        if turn.confirmed && !running.turns.contains(&turn.id) {
            lost(tx, &turn)?;
        }
    }
    Ok(())
}

pub(crate) fn lost(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    let failure = Failure {
        code: "turn_lost".into(),
        message: "The turn is no longer running on its machine. It may have restarted.".into(),
    };
    change_turn(tx, turn, Change::Failed, Some(failure))
}

fn active(tx: &Tx<'_>, machine: MachineId, id: TurnId) -> Result<Turn> {
    agents_store::turn_on(tx.connection(), machine, id)?
        .filter(|turn| !turn.state.has_ended())
        .ok_or_else(turn_gone)
}

fn turn_gone() -> Error {
    Error::conflict("turn_ended", "This turn has ended or is not on this machine.")
}

/// Not a database error, which would make the machine send the event again forever.
fn duplicate() -> Error {
    Error::conflict("duplicate_id", "This ID was used before.")
}
