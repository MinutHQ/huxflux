use huxflux_kernel::{AgentId, EntryId, Error, Result, check_name};
use huxflux_machines::{check_access, machines};
use huxflux_policy::{Caller, Subject, copy_levels};
use huxflux_profiles::{access_of, copy_access};
use huxflux_protocol::CopyFiles;
use huxflux_store::Tx;
use huxflux_tools::role;
use huxflux_workspaces::{NewWorkspace, Workspace, WorkspaceState, create_workspace, workspace};

use crate::{
    agents_copies::{NewCopy, copy_conversation},
    agents_entry_store::visible_entry,
    agents_limits::check_room,
    agents_model::{AgentRecord, agent_not_found},
    agents_naming::NameSource,
    agents_reading_flow::read_up_to,
    agents_replies::entry_not_found,
    agents_store,
    agents_versions::PastTurn,
    agents_versions_flow::{check_not_moving, no_files},
    agents_versions_store,
    commands::{
        create_agent::{add, own_line},
        go_back::not_a_point,
    },
};

/// Starts another worker that knows what this one knew at some moment. The original doesn't notice.
pub fn copy_agent(tx: &mut Tx<'_>, caller: Caller, id: AgentId, new: NewCopy) -> Result<AgentId> {
    caller.require_user()?;
    let from = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    check_not_moving(tx, id)?;
    let project = role(tx.connection(), id)?.1;
    check_room(tx.connection(), project, None)?;
    let (name, name_source) = match new.name {
        Some(name) => (check_name(&name)?.to_owned(), NameSource::User),
        None => (name_of_copy(&from.name), NameSource::Task),
    };
    let place = workspace(tx.connection(), from.workspace)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "The agent's workspace is missing."))?;

    let mut turns = agents_versions_store::turns(tx.connection(), id)?;
    turns.retain(|turn| !turn.hidden);
    let end = end_of(tx, id, &turns, (new.before, new.after))?;
    let next = end.and_then(|end| turns.get(end)).cloned();
    turns.truncate(end.unwrap_or(turns.len()));
    let copy = new.files.then(|| files_of(tx, &from, &place, next.as_ref())).transpose()?;

    let copied = AgentId::generate();
    let line = place.repository.map(|_| own_line(tx, copied, &name)).transpose()?;
    let files =
        NewWorkspace { repository: place.repository, line, base: place.base, project, direct: false, copy };
    let to = AgentRecord {
        id: copied,
        name,
        name_source,
        workspace: create_workspace(tx, from.machine, files)?,
        started_by: None,
        connection: None,
        ..from.clone()
    };
    add(tx, caller, &to, project, Some(id))?;
    copy_levels(tx, id, copied)?;
    copy_access(tx, caller, id, copied)?;
    let access = access_of(tx.connection(), Subject { agent: copied, project })?;
    check_access(tx.connection(), from.machine, access.runs_in, access.level)?;
    copy_conversation(tx, &from, &to, &turns, (place.folder.as_deref(), new.files))?;
    read_up_to(tx, copied, u64::MAX)?;
    Ok(copied)
}

/// The first turn that the copy doesn't have.
fn end_of(
    tx: &Tx<'_>,
    agent: AgentId,
    turns: &[PastTurn],
    which: (Option<EntryId>, Option<EntryId>),
) -> Result<Option<usize>> {
    let active = agents_store::active_turn(tx.connection(), agent)?.map(|turn| turn.id);
    match which {
        (None, None) => Ok(turns.iter().position(|turn| Some(turn.id) == active)),
        (Some(message), None) => {
            turns.iter().position(|turn| turn.message == message).map(Some).ok_or_else(not_a_point)
        }
        (None, Some(entry)) => {
            let turn = visible_entry(tx.connection(), agent, entry)?.ok_or_else(entry_not_found)?.turn;
            if Some(turn) == active {
                let text = "The agent still works on this. Wait until it is done.";
                return Err(Error::conflict("turn_running", text));
            }
            let place = turns.iter().position(|one| one.id == turn).ok_or_else(entry_not_found)?;
            Ok(Some(place + 1).filter(|next| *next < turns.len()))
        }
        _ => Err(Error::invalid("invalid_copy", "Choose `before` or `after`, and not both.")),
    }
}

/// As they were before `next`, or as they are now.
fn files_of(
    tx: &Tx<'_>,
    from: &AgentRecord,
    place: &Workspace,
    next: Option<&PastTurn>,
) -> Result<CopyFiles> {
    if place.repository.is_none() || place.state != WorkspaceState::Ready {
        return Err(no_files());
    }
    if let Some(next) = next {
        let saved = next.saved.then(|| next.id.to_string()).ok_or_else(no_files)?;
        return Ok(CopyFiles { workspace: place.id, saved: Some(saved) });
    }
    let known = machines(tx.connection())?;
    if !known.iter().any(|machine| machine.id == from.machine && (machine.connected || machine.asleep)) {
        let text = "The files as they are now can only be copied while the worker's machine is connected.";
        return Err(Error::conflict("machine_offline", text));
    }
    Ok(CopyFiles { workspace: place.id, saved: None })
}

fn name_of_copy(name: &str) -> String {
    const MARK: &str = " (copy)";
    let start: String = name.trim_end_matches(MARK).chars().take(90).collect();
    format!("{}{MARK}", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_copy_is_always_allowed() {
        assert_eq!(name_of_copy("Fix login"), "Fix login (copy)");
        assert_eq!(name_of_copy("Fix login (copy)"), "Fix login (copy)");
        assert!(check_name(&name_of_copy(&"å".repeat(100))).is_ok());
    }
}
