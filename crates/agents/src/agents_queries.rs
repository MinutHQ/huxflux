use std::collections::BTreeMap;

use huxflux_kernel::{Account, AgentId, CommandId, Error, MachineId, ProjectId, Result, TurnId, WorkspaceId};
use huxflux_protocol::Handover;
use huxflux_tools::{Role, role, roles};
use huxflux_workspaces::{Place, WorkspaceState, places, workspace};
use rusqlite::Connection;

use crate::{
    agents_activity::activity,
    agents_archive_store::{self, is_archived},
    agents_entries::{ChatTurn, Entry},
    agents_entry_store, agents_files_store,
    agents_handover::{self, MAX_HANDOVER},
    agents_harness_store,
    agents_harness_store::unreported,
    agents_in_use::in_use,
    agents_list_store::{self, Listed},
    agents_model::{
        Agent, AgentFile, AgentRecord, LastTurn, Message, Question, Settings, Turn, TurnResult,
        agent_not_found,
    },
    agents_names::line_name,
    agents_naming::Naming,
    agents_naming_store,
    agents_offered::{known, with_changes},
    agents_reading_flow::asked,
    agents_seat::Seat,
    agents_sessions::{Context, SwitchCost, TurnPlace},
    agents_store,
    agents_turn::TurnState,
    agents_turns_store, agents_usage_store,
    agents_versions::{Point, SavedVersion, Version},
    agents_versions_store,
    commands::change_harness::account_with,
};

/// Of one that was deleted, little more than its name is left.
pub fn agent(connection: &Connection, id: AgentId) -> Result<Agent> {
    let listed = agents_list_store::listed_one(connection, id)?.ok_or_else(agent_not_found)?;
    let asked = asked(connection)?.get(&id).copied();
    let place = places(connection, Some(listed.record.workspace))?.remove(&listed.record.workspace);
    Ok(describe(listed, &connected_machines(connection)?, role(connection, id)?, asked, place))
}

pub fn agent_in(connection: &Connection, workspace: WorkspaceId) -> Result<Option<AgentId>> {
    Ok(agents_store::agent_in(connection, workspace)?.map(|agent| agent.id))
}

/// The one that goes on with this conversation of a harness. Without those that were deleted.
pub fn agent_with_session(connection: &Connection, harness: &str, session: &str) -> Result<Option<AgentId>> {
    agents_harness_store::agent_with(connection, harness, session)
}

/// Whether the user hasn't deleted it. It can be in the archive.
pub fn is_kept(connection: &Connection, id: AgentId) -> Result<bool> {
    agents_archive_store::is_kept(connection, id)
}

/// Whether it can still do anything. It ends with its workspace or its machine, and when the user archives it.
pub fn is_active(connection: &Connection, id: AgentId) -> Result<bool> {
    let Some(agent) = agents_store::agent(connection, id)? else { return Ok(false) };
    if is_archived(connection, id)? {
        return Ok(false);
    }
    let machines = huxflux_machines::machines(connection)?;
    Ok(machines.iter().any(|machine| machine.id == agent.machine) && has_workspace(connection, &agent)?)
}

/// How many agents have a turn, also those that wait for the user in it.
pub fn agents_at_work(connection: &Connection) -> Result<u32> {
    agents_store::active_turns(connection)
}

pub(crate) fn has_workspace(connection: &Connection, agent: &AgentRecord) -> Result<bool> {
    let state = workspace(connection, agent.workspace)?.map(|workspace| workspace.state);
    Ok(matches!(state, Some(WorkspaceState::Planned | WorkspaceState::Preparing | WorkspaceState::Ready)))
}

/// Also archived ones.
pub fn agents(connection: &Connection) -> Result<Vec<Agent>> {
    described(connection, agents_list_store::listed(connection, None)?)
}

/// Either those that the user has archived, or the others.
pub fn agents_in_list(connection: &Connection, archived: bool) -> Result<Vec<Agent>> {
    described(connection, agents_list_store::listed(connection, Some(archived))?)
}

/// There can be thousands, so nothing here may take a query for each.
fn described(connection: &Connection, listed: Vec<Listed>) -> Result<Vec<Agent>> {
    let (connected, roles) = (connected_machines(connection)?, roles(connection)?);
    let (asked, placed) = (asked(connection)?, places(connection, None)?);
    let agent = |listed: Listed| {
        let id = listed.record.id;
        let role = roles.get(&id).copied().unwrap_or((Role::Worker, None));
        let place = placed.get(&listed.record.workspace).cloned();
        describe(listed, &connected, role, asked.get(&id).copied(), place)
    };
    Ok(listed.into_iter().map(agent).collect())
}

/// How full its memory was after the last turn. Missing if the harness it uses now didn't say.
pub fn context(connection: &Connection, id: AgentId) -> Result<Option<Context>> {
    let agent = agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let now = agents_harness_store::session(connection, id, &agent.seat())?;
    Ok(now.tokens.map(|tokens| Context { tokens, size: now.size }))
}

/// Also a turn that has ended. `None` if this machine doesn't have it.
pub fn turn_on(connection: &Connection, machine: MachineId, turn: TurnId) -> Result<Option<TurnPlace>> {
    placed(connection, agents_store::turn_on(connection, machine, turn)?)
}

/// The turn that this command started, if it is one of those.
pub fn turn_started_by(
    connection: &Connection,
    machine: MachineId,
    command: CommandId,
) -> Result<Option<TurnPlace>> {
    placed(connection, agents_store::turn_started_by(connection, machine, command)?)
}

fn placed(connection: &Connection, turn: Option<Turn>) -> Result<Option<TurnPlace>> {
    let Some(Turn { id, agent, harness, account, .. }) = turn else { return Ok(None) };
    Ok(Some(TurnPlace { turn: id, agent, harness, account, project: role(connection, agent)?.1 }))
}

/// The accounts on this machine that hold up an agent because their usage limit is reached. With the time when it
/// resets, if that is known.
pub fn accounts_at_limit(
    connection: &Connection,
    machine: MachineId,
    now_ms: i64,
) -> Result<BTreeMap<Seat, Option<i64>>> {
    agents_usage_store::reached(connection, machine, now_ms)
}

/// How agents get their names.
pub fn naming(connection: &Connection) -> Result<Naming> {
    agents_naming_store::naming(connection)
}

pub fn settings(connection: &Connection, id: AgentId) -> Result<Settings> {
    let agent = agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let own = agents_harness_store::offered(connection, id, &agent.harness)?;
    let offered_to_another = own.is_none();
    let offered = match own {
        Some(own) => with_changes(Some(own), &unreported(connection, id, &agent.harness)?),
        None => agents_harness_store::offered_to_others(connection, agent.machine, &agent.harness)?,
    };
    let offered_to_another = offered_to_another && offered.is_some();
    let known = known(offered.as_ref());
    Ok(Settings { harness: agent.harness, chosen: agent.settings, offered, offered_to_another, known })
}

/// What the next turn costs with this harness and account if nothing is in its cache. By default, with the current
/// one, such as after a change of model.
pub fn switch_cost(connection: &Connection, id: AgentId, seat: Option<&Seat>) -> Result<SwitchCost> {
    let agent = agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let current = agent.seat();
    let known = agents_harness_store::session(connection, id, seat.unwrap_or(&current))?.opened();
    let entries = agents_entry_store::entries_since(connection, id, known.seen, None)?;
    Ok(known.cost(agents_handover::handover(&entries, MAX_HANDOVER).text.len()))
}

/// The same for a change that names a harness, an account of it, or both.
pub(crate) fn cost_of_change(
    connection: &Connection,
    id: AgentId,
    harness: Option<String>,
    account: Option<Account>,
) -> Result<SwitchCost> {
    let agent = agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let harness = harness.unwrap_or_else(|| agent.harness.clone());
    let account = account.map_or_else(|| account_with(connection, &agent, &harness), Ok)?;
    switch_cost(connection, id, Some(&Seat { harness, account }))
}

/// What the machine passes on at the start of this turn.
pub(crate) fn handover(connection: &Connection, machine: MachineId, turn: TurnId) -> Result<Handover> {
    let turn = agents_store::turn_on(connection, machine, turn)?
        .filter(|turn| turn.handover && !turn.state.has_ended())
        .ok_or_else(|| Error::not_found("no_handover", "There is nothing to hand over for this turn."))?;
    let known = agents_harness_store::session(connection, turn.agent, &turn.seat())?;
    let entries = agents_entry_store::entries_since(connection, turn.agent, known.seen, Some(&turn))?;
    Ok(agents_handover::handover(&entries, MAX_HANDOVER))
}

/// The messages that the conversation can go back to, oldest first.
pub fn points(connection: &Connection, id: AgentId) -> Result<Vec<Point>> {
    agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let turns = agents_versions_store::turns(connection, id)?.into_iter();
    let turns = turns.filter(|turn| !turn.hidden && turn.entries.is_some());
    Ok(turns.map(|turn| Point { message: turn.message, turn: turn.id, files: turn.saved }).collect())
}

/// What the conversation was before the user went to another moment, newest first.
pub fn versions(connection: &Connection, id: AgentId) -> Result<Vec<Version>> {
    agents_store::agent(connection, id)?.ok_or_else(agent_not_found)?;
    let versions = agents_versions_store::versions(connection, id)?.into_iter();
    let describe = |version: SavedVersion| Version {
        id: version.id,
        turns: version.turns.len(),
        files: version.saved,
        left_at_ms: version.left_at_ms,
    };
    Ok(versions.map(describe).collect())
}

/// In the order in which they will be sent.
pub fn waiting_messages(connection: &Connection, agent: AgentId) -> Result<Vec<Message>> {
    let mut waiting = agents_store::waiting_messages(connection, agent)?;
    // The user can go back while a message waits.
    for quote in waiting.iter_mut().filter_map(|message| message.reply_to.as_mut()) {
        let entry = agents_entry_store::visible_entry(connection, agent, quote.entry)?;
        quote.position = entry.map(|entry| entry.position);
    }
    Ok(waiting)
}

/// The newest message to this agent that has exactly these words and that the user wrote.
pub fn user_message(connection: &Connection, agent: AgentId, words: &str) -> Result<Option<Message>> {
    agents_store::user_message(connection, agent, words)
}

/// The last thing that the agent said in this turn. Nothing if the user started it, because that answer is for them.
pub fn said_in(connection: &Connection, turn: TurnId) -> Result<Option<String>> {
    let Some(turn) = agents_store::turn(connection, turn)? else { return Ok(None) };
    match agents_store::message(connection, turn.message)? {
        Some(message) if !message.is_from_user() => agents_naming_store::reply_in(connection, turn.id),
        _ => Ok(None),
    }
}

/// The same, in the newest turn that has finished.
pub fn said_last(connection: &Connection, agent: AgentId) -> Result<Option<String>> {
    match agents_store::newest_finished(connection, agent)? {
        Some(turn) => said_in(connection, turn),
        None => Ok(None),
    }
}

/// Of the newest turn.
pub fn turn_result(connection: &Connection, agent: AgentId) -> Result<Option<TurnResult>> {
    let Some(turn) = agents_store::newest_turn(connection, agent)? else { return Ok(None) };
    let asked_by =
        agents_store::message(connection, turn.message)?.and_then(|message| message.author.worker());
    let reply = agents_naming_store::reply_in(connection, turn.id)?;
    Ok(Some(TurnResult { state: turn.state, failure: turn.failure, asked_by, reply }))
}

/// For a line that belongs to more than one agent, named like theirs. `otherwise` is for a name without words.
pub fn new_line_name(connection: &Connection, name: &str, otherwise: &str) -> Result<String> {
    Ok(line_name(&naming(connection)?.line_prefix, name, otherwise))
}

/// Whether this agent leads the project that the other one is in.
pub(crate) fn leads(connection: &Connection, leader: AgentId, agent: AgentId) -> Result<bool> {
    let (role, project) = role(connection, leader)?;
    let (_, theirs) = huxflux_tools::role(connection, agent)?;
    Ok(role == Role::Leader && project.is_some() && project == theirs)
}

/// The files that the user asked for, newest first.
pub fn files(connection: &Connection, agent: AgentId) -> Result<Vec<AgentFile>> {
    agents_files_store::files_of(connection, agent)
}

pub fn open_questions(connection: &Connection, agent: AgentId) -> Result<Vec<Question>> {
    match agents_store::active_turn(connection, agent)? {
        Some(turn) => agents_store::open_questions(connection, turn.id),
        None => Ok(Vec::new()),
    }
}

/// Whether the agent had a turn at any moment between these two.
pub fn had_turn(connection: &Connection, agent: AgentId, from_ms: i64, to_ms: i64) -> Result<bool> {
    agents_store::had_turn(connection, agent, from_ms, to_ms)
}

/// Of every agent that had a turn, oldest first.
pub fn last_turns(connection: &Connection) -> Result<Vec<LastTurn>> {
    let turns = agents_store::last_turns(connection)?.into_iter();
    Ok(turns
        .map(|Turn { id, agent, state, failure, dismissed, .. }| LastTurn {
            agent,
            turn: id,
            state,
            failure,
            dismissed,
        })
        .collect())
}

/// Since when no agent works on this machine, in Unix milliseconds. `None` while one works or waits for an answer.
///
/// A turn that hasn't been sent waits for something else, such as a paused project.
pub fn quiet_since(connection: &Connection, machine: MachineId) -> Result<Option<i64>> {
    let active = agents_store::active_turns_on(connection, machine)?;
    if active.iter().any(|turn| turn.state != TurnState::Queued) {
        return Ok(None);
    }
    Ok(Some(agents_store::last_end_on(connection, machine)?.unwrap_or_default()))
}

/// Newest first. Pass the last `position` as `before` to load older entries.
pub fn transcript(
    connection: &Connection,
    agent: AgentId,
    before: Option<u64>,
    limit: u32,
) -> Result<Vec<Entry>> {
    agents_entry_store::entries(connection, agent, before, limit)
}

/// The newest first, and only those before the turn `before`.
pub fn turns(
    connection: &Connection,
    agent: AgentId,
    before: Option<TurnId>,
    limit: u32,
) -> Result<Vec<ChatTurn>> {
    let turns = agents_turns_store::turns_before(connection, agent, before, limit)?;
    Ok(turns.into_iter().map(Into::into).collect())
}

fn connected_machines(connection: &Connection) -> Result<Vec<MachineId>> {
    let machines = huxflux_machines::machines(connection)?;
    Ok(machines.into_iter().filter(|machine| machine.connected).map(|machine| machine.id).collect())
}

fn describe(
    listed: Listed,
    connected: &[MachineId],
    (role, project): (Role, Option<ProjectId>),
    asked: Option<u64>,
    place: Option<Place>,
) -> Agent {
    let Listed {
        record,
        offered,
        turn,
        doing,
        usage_limit,
        is_moving,
        waiting_messages,
        tokens,
        naming,
        marks,
        active_at_ms,
        archived_at_ms,
        pinned_at_ms,
        is_deleting,
    } = listed;
    let connected = connected.contains(&record.machine);
    let uses = |category| in_use(offered.as_ref(), &record.settings, category);
    let Place { repository, line } = place.unwrap_or_default();
    Agent {
        activity: activity(turn, usage_limit.as_ref(), is_moving, connected),
        doing,
        model: uses("model"),
        effort: uses("thought_level"),
        repository,
        line,
        usage_limit,
        waiting_messages,
        project,
        leads: role == Role::Leader,
        tokens,
        reading: marks.with(asked).reading((role, project)),
        id: record.id,
        name: record.name,
        name_source: record.name_source,
        naming,
        harness: record.harness,
        account: record.account,
        machine: record.machine,
        workspace: record.workspace,
        started_by: record.started_by,
        connection: record.connection,
        chosen_because: record.chosen_because,
        active_at_ms,
        archived_at_ms,
        pinned_at_ms,
        is_deleting,
    }
}
