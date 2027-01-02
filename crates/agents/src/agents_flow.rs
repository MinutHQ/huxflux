//! Starting, changing and ending turns, and moving messages from the queue into them.

use huxflux_files::stop_using;
use huxflux_kernel::{Account, AgentId, EntryId, Error, Result, TurnId};
use huxflux_machines::{check_account, send_command};
use huxflux_profiles::note_turn;
use huxflux_protocol::{Failure, ItemKind, SEND_INPUT, SESSION_LOST, START_TURN, SendInput, StartTurn};
use huxflux_sandboxes::check_fits;
use huxflux_store::{NewEvent, Tx, current_seq};
use huxflux_tools::tool_names;
use huxflux_workspaces::{
    Workspace, WorkspaceState, begin_setup, begin_workspace, waits_for_setup, workspace,
};

use crate::{
    agents_access::reach,
    agents_archive_flow::go_on_deleting,
    agents_archiving_flow::{rest_after, work_goes_on},
    agents_commands::too_early,
    agents_entry_store,
    agents_events::AgentEvent,
    agents_harness_store,
    agents_limits::is_held,
    agents_model::{AgentRecord, Delivery, Message, MessageState, Turn, agent_not_found},
    agents_naming_flow::{first_message, name_line, turn_ended},
    agents_reading_store,
    agents_sessions::{HarnessSession, TurnResult},
    agents_store,
    agents_tags_flow::{input, worker_spoke},
    agents_turn::{Change, TurnState, next},
    agents_usage_store, agents_versions_store,
};

const SESSION_LOST_NOTICE: &str = "The agent no longer had this conversation. It goes on in a new session and \
                                   gets everything that was said.";

/// Saves a new message and sends it on its way.
pub(crate) fn add_message(
    tx: &mut Tx<'_>,
    agent: &AgentRecord,
    message: &Message,
    actor: Option<String>,
    delivery: Delivery,
    key: Option<&str>,
) -> Result<()> {
    agents_store::add_message(tx.connection(), message, key)?;
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        actor,
        &AgentEvent::MessageSent(message.clone()),
    )?)?;
    first_message(tx, agent, message)?;
    // Agents don't look for commands in what comes into a turn.
    if delivery == Delivery::ThisTurn && !message.command && !message.held {
        send_into_turn(tx, agent, message)?;
    }
    start_next(tx, agent.id)
}

fn send_into_turn(tx: &mut Tx<'_>, agent: &AgentRecord, message: &Message) -> Result<()> {
    let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)? else {
        return Ok(());
    };
    if matches!(turn.state, TurnState::Queued | TurnState::Stopping) {
        return Ok(());
    }
    let input = SendInput { turn: turn.id, message: input(tx.connection(), message.clone())? };
    let command = send_command(tx, agent.machine, SEND_INPUT, serde_json::to_value(input)?)?;
    agents_store::send_into(tx.connection(), message.id, turn.id, Some(command))
}

/// The only way a turn changes. When it ends, the next message in the queue starts a new one.
pub(crate) fn change_turn(
    tx: &mut Tx<'_>,
    turn: &Turn,
    change: Change,
    failure: Option<Failure>,
) -> Result<()> {
    let turn = apply(tx, turn, change, failure)?;
    if turn.state.has_ended() {
        turn_ended(tx, &turn)?;
        worker_spoke(tx, &turn)?;
        start_next(tx, turn.agent)?;
        rest_after(tx, &turn)?;
    }
    Ok(())
}

/// Starts a turn with the next message in the queue, unless one is active or it has to wait for something else.
pub(crate) fn start_next(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    if go_on_deleting(tx, agent)?
        || is_held(tx.connection(), agent)?
        || agents_usage_store::limit(tx.connection(), agent)?.is_some()
        || agents_versions_store::is_moving(tx.connection(), agent)?
    {
        return Ok(());
    }
    let agent = agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    while agents_store::active_turn(tx.connection(), agent.id)?.is_none() {
        let Some(message) = agents_store::next_in_queue(tx.connection(), agent.id)? else {
            return Ok(());
        };
        start_turn(tx, &agent, &message)?;
    }
    Ok(())
}

/// Only without an active turn.
pub(crate) fn start_turn(tx: &mut Tx<'_>, agent: &AgentRecord, message: &Message) -> Result<()> {
    let turn = Turn {
        id: TurnId::generate(),
        agent: agent.id,
        message: message.id,
        state: TurnState::Queued,
        confirmed: false,
        harness: String::new(),
        account: Account::First,
        handover: false,
        failure: None,
        dismissed: false,
        started_at_ms: Some(tx.now().as_millisecond()),
        ended_at_ms: None,
    };
    work_goes_on(tx, agent.id)?;
    save_and_publish(tx, &turn)?;
    agents_store::send_into(tx.connection(), message.id, turn.id, None)?;
    send_when_ready(tx, agent, &turn)
}

/// Sends a queued turn to the machine, or ends it if its workspace will never be ready.
fn send_when_ready(tx: &mut Tx<'_>, agent: &AgentRecord, turn: &Turn) -> Result<()> {
    if is_held(tx.connection(), agent.id)? {
        return Ok(());
    }
    let Workspace { state, folder, failure, .. } = workspace(tx.connection(), agent.workspace)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "The agent's workspace is missing."))?;
    let folder = match (state, folder) {
        (WorkspaceState::Ready, Some(_)) if waits_for_setup(tx.connection(), agent.workspace)? => {
            return Ok(());
        }
        (WorkspaceState::Ready, Some(folder)) => folder,
        (WorkspaceState::Planned, _) => {
            let Err(error) = begin_workspace(tx, agent.workspace) else { return Ok(()) };
            let failure = Failure { code: error.code().into(), message: error.message().into() };
            return apply(tx, turn, Change::Failed, Some(failure)).map(drop);
        }
        (WorkspaceState::Preparing | WorkspaceState::Removing, _) => return Ok(()),
        _ => {
            let failure = failure.unwrap_or_else(|| Failure {
                code: "no_workspace".into(),
                message: "The agent has no workspace.".into(),
            });
            return apply(tx, turn, Change::Failed, Some(failure)).map(drop);
        }
    };
    // Either side can change while the agent works, so once at the start isn't enough.
    let fits = check_fits(tx.connection(), agent.machine, &reach(tx.connection(), agent.id)?)
        .and_then(|()| check_account(tx.connection(), agent.machine, &agent.harness, agent.account));
    if let Err(error) = fits {
        let failure = Failure { code: error.code().into(), message: error.message().into() };
        return apply(tx, turn, Change::Failed, Some(failure)).map(drop);
    }
    if let Some(failure) = command_too_early(tx, agent, turn)? {
        return apply(tx, turn, Change::Failed, Some(failure)).map(drop);
    }
    let turn = send_start(tx, agent, turn, folder)?;
    apply(tx, &turn, Change::Sent, None).map(drop)
}

/// The harness can't go on with its session, so it starts from nothing and gets everything handed over.
pub(crate) fn start_anew(tx: &mut Tx<'_>, turn: &Turn, failure: Failure) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), turn.agent)?.ok_or_else(agent_not_found)?;
    let known = agents_harness_store::session(tx.connection(), turn.agent, &turn.seat())?;
    if known.session.is_none() {
        // It already started from nothing, so trying again would never end.
        return change_turn(tx, turn, Change::Failed, Some(failure));
    }
    forget_session(tx, turn)?;
    let folder = workspace(tx.connection(), agent.workspace)?.and_then(|workspace| workspace.folder);
    match folder {
        Some(folder) if turn.state == TurnState::Starting => {
            if let Some(failure) = command_too_early(tx, &agent, turn)? {
                return change_turn(tx, turn, Change::Failed, Some(failure));
            }
            if failure.code == SESSION_LOST {
                tell_user(tx, turn, SESSION_LOST_NOTICE)?;
            }
            send_start(tx, &agent, turn, folder).map(drop)
        }
        _ => change_turn(tx, turn, Change::Failed, Some(failure)),
    }
}

fn command_too_early(tx: &Tx<'_>, agent: &AgentRecord, turn: &Turn) -> Result<Option<Failure>> {
    let message = agents_store::message(tx.connection(), turn.message)?;
    Ok(message.map(|message| too_early(tx.connection(), agent, &message)).transpose()?.flatten())
}

fn forget_session(tx: &Tx<'_>, turn: &Turn) -> Result<()> {
    let nothing = HarnessSession::default();
    agents_harness_store::save_session(tx.connection(), turn.agent, &turn.seat(), &nothing)
}

fn tell_user(tx: &mut Tx<'_>, turn: &Turn, text: &str) -> Result<()> {
    let (id, content) = (EntryId::generate(), serde_json::json!({ "text": text }));
    agents_entry_store::add_entry(
        tx.connection(),
        Some(tx.now().as_millisecond()),
        (turn.agent, turn.id),
        id,
        ItemKind::Notice.as_str(),
        Some(&content),
    )?;
    publish_entry(tx, turn.agent, id)
}

/// The same as in the transcript, so that apps can add it there as it is.
pub(crate) fn publish_entry(tx: &mut Tx<'_>, agent: AgentId, id: EntryId) -> Result<()> {
    let Some(entry) = agents_entry_store::entry(tx.connection(), id)? else { return Ok(()) };
    tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::EntryAdded(entry))?)
}

fn send_start(tx: &mut Tx<'_>, agent: &AgentRecord, turn: &Turn, folder: String) -> Result<Turn> {
    let message = agents_store::message(tx.connection(), turn.message)?
        .ok_or_else(|| Error::not_found("message_not_found", "The turn's message is missing."))?;
    let known = agents_harness_store::session(tx.connection(), agent.id, &agent.seat())?.opened();
    let handover =
        known.needs_handover(agents_entry_store::newest(tx.connection(), agent.id, Some(turn.message))?);
    agents_harness_store::save_session(tx.connection(), agent.id, &agent.seat(), &known)?;
    let start = StartTurn {
        turn: turn.id,
        agent: agent.id,
        harness: agent.harness.clone(),
        account: agent.account,
        workspace: agent.workspace,
        folder,
        session: known.session,
        fork_at: known.fork_at,
        handover,
        settings: agent.settings.clone(),
        tools: tool_names(tx.connection(), agent.id)?,
        message: input(tx.connection(), message)?,
        limits: reach(tx.connection(), agent.id)?,
    };
    note_turn(tx, &start.limits)?;
    let command = send_command(tx, agent.machine, START_TURN, serde_json::to_value(start)?)?;
    agents_store::set_start(tx.connection(), turn.id, command, &agent.seat(), handover)?;
    Ok(Turn { harness: agent.harness.clone(), account: agent.account, handover, ..turn.clone() })
}

pub(crate) fn workspace_changed(tx: &mut Tx<'_>, workspace: &Workspace) -> Result<()> {
    let Some(agent) = agents_store::agent_in(tx.connection(), workspace.id)? else {
        return Ok(());
    };
    name_line(tx, &agent)?;
    let limits = reach(tx.connection(), agent.id)?;
    begin_setup(tx, workspace, limits)?;
    go_on(tx, agent.id)
}

/// What kept the agent waiting may be over.
pub(crate) fn go_on(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), agent)?.ok_or_else(agent_not_found)?;
    if let Some(turn) = agents_store::active_turn(tx.connection(), agent.id)?
        && turn.state == TurnState::Queued
    {
        send_when_ready(tx, &agent, &turn)?;
    }
    start_next(tx, agent.id)
}

/// The agent has received the message, so it becomes part of the transcript.
pub(crate) fn deliver(tx: &mut Tx<'_>, message: &Message, turn: TurnId) -> Result<()> {
    if message.state != MessageState::Waiting {
        return Ok(());
    }
    agents_entry_store::add_entry(
        tx.connection(),
        Some(tx.now().as_millisecond()),
        (message.agent, turn),
        message.id,
        ItemKind::Message.as_str(),
        None,
    )?;
    publish_entry(tx, message.agent, message.id)?;
    set_message_state(tx, message, MessageState::Delivered)
}

pub(crate) fn set_message_state(tx: &mut Tx<'_>, message: &Message, state: MessageState) -> Result<()> {
    agents_store::save_message_state(tx.connection(), message.id, state)?;
    if state == MessageState::Cancelled {
        stop_using(tx, &message.id.to_string())?;
    }
    tx.publish(NewEvent::new(
        format!("agent:{}", message.agent),
        None,
        &AgentEvent::MessageChanged { id: message.id, state },
    )?)
}

fn apply(tx: &mut Tx<'_>, turn: &Turn, change: Change, failure: Option<Failure>) -> Result<Turn> {
    let Some(state) = next(turn.state, change) else {
        let text = format!("A turn that is {} can't change like this.", turn.state.as_str());
        let code = if turn.state.has_ended() { "turn_ended" } else { "unexpected_change" };
        return Err(Error::conflict(code, text));
    };
    let confirmed = turn.confirmed || change == Change::Confirmed;
    let failure = failure.filter(|_| state == TurnState::Failed);
    let changed = state != turn.state;
    let ended_at_ms = state.has_ended().then(|| tx.now().as_millisecond());
    let turn = Turn { state, confirmed, failure, ended_at_ms, ..turn.clone() };
    agents_store::save_turn(tx.connection(), &turn)?;
    if changed {
        publish(tx, &turn)?;
    }
    // The user knows about a turn that they stopped.
    if changed && matches!(state, TurnState::Finished | TurnState::Failed) {
        agents_reading_store::save_news(tx.connection(), turn.agent, current_seq(tx.connection())?)?;
    }
    if state.has_ended() {
        remember(tx, &turn)?;
        settle_messages(tx, &turn)?;
    }
    Ok(turn)
}

/// What the harness knows now.
fn remember(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    if !turn.confirmed {
        return Ok(());
    }
    if turn.failure.as_ref().is_some_and(|failure| failure.code == SESSION_LOST) {
        return forget_session(tx, turn);
    }
    let result = TurnResult {
        handover: turn.handover,
        finished: turn.state == TurnState::Finished,
        replied: agents_entry_store::has_reply(tx.connection(), turn.id)?,
    };
    let newest = agents_entry_store::newest(tx.connection(), turn.agent, None)?;
    let known = agents_harness_store::session(tx.connection(), turn.agent, &turn.seat())?;
    agents_harness_store::save_session(
        tx.connection(),
        turn.agent,
        &turn.seat(),
        &known.after(result, newest),
    )
}

/// The message that started the turn is not tried again, or a failure would repeat forever.
fn settle_messages(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    for message in agents_store::undelivered_in(tx.connection(), turn.id)? {
        if message.id != turn.message {
            agents_store::return_to_queue(tx.connection(), message.id)?;
        } else if turn.state == TurnState::Stopped {
            set_message_state(tx, &message, MessageState::Cancelled)?;
        } else {
            set_message_state(tx, &message, MessageState::Failed)?;
        }
    }
    Ok(())
}

fn save_and_publish(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    agents_store::save_turn(tx.connection(), turn)?;
    publish(tx, turn)
}

fn publish(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    tx.publish(NewEvent::new(
        format!("agent:{}", turn.agent),
        None,
        &AgentEvent::TurnChanged(turn.clone().into()),
    )?)
}
