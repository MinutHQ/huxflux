//! How a project changes, and what follows from it.

use huxflux_agents::{Limits, choices_in, is_active, set_choices, set_limits};
use huxflux_kernel::{AgentId, Error, ProjectId, Result};
use huxflux_policy::{Caller, Scope, Subject, apply_preset};
use huxflux_store::{NewEvent, Tx};
use huxflux_tasks::set_project_gates;
use huxflux_tools::{Role, role, set_role};
use rusqlite::Connection;

use crate::{
    projects_events::{ProjectEvent, ProjectNews},
    projects_merging::go_on_merging,
    projects_model::{ProjectChange, ProjectRecord, ProjectState, project_not_found},
    projects_store,
};

pub(crate) fn find(connection: &Connection, id: ProjectId) -> Result<ProjectRecord> {
    projects_store::project(connection, id)?.ok_or_else(project_not_found)
}

/// The project of a leader that is calling, and who it is.
pub(crate) fn led_by(connection: &Connection, caller: Caller) -> Result<(ProjectRecord, Subject)> {
    let found = match caller {
        Caller::Agent(subject) => {
            projects_store::led_by(connection, subject.agent)?.map(|project| (project, subject))
        }
        Caller::User | Caller::Outside(_) => None,
    };
    found.ok_or_else(|| Error::denied("leaders_only", "Only the leader of a project can do this."))
}

pub(crate) fn publish(
    tx: &mut Tx<'_>,
    by: Option<Caller>,
    project: &ProjectRecord,
    happened: fn(ProjectNews) -> ProjectEvent,
) -> Result<()> {
    let news = ProjectNews {
        id: project.id,
        name: project.name.clone(),
        state: project.state,
        leader: project.leader,
        has_proposal: project.proposal.is_some(),
    };
    tx.publish(NewEvent::new(format!("project:{}", project.id), by.map(Caller::name), &happened(news))?)
}

/// The only way that someone changes a project. Its agents feel new limits at once.
pub(crate) fn save(
    tx: &mut Tx<'_>,
    caller: Caller,
    project: &ProjectRecord,
    happened: fn(ProjectNews) -> ProjectEvent,
) -> Result<()> {
    projects_store::save_project(tx.connection(), project)?;
    publish(tx, Some(caller), project, happened)?;
    let limits = Limits {
        workers: if project.state == ProjectState::Draft { Some(0) } else { project.workers },
        tokens: project.tokens,
        paused: matches!(project.state, ProjectState::Paused | ProjectState::Closed),
    };
    set_limits(tx, project.id, limits)?;
    settle(tx, project.id)
}

/// The rules that the user chose. The same preset again resets single rules that were changed since.
pub(crate) fn set_rules(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: ProjectId,
    change: &ProjectChange,
) -> Result<()> {
    if let Some(preset) = change.preset {
        apply_preset(tx, caller, Scope::Project(id), preset)?;
    }
    if let Some(gates) = &change.gates {
        set_project_gates(tx, caller, id, gates)?;
    }
    change.choices.as_ref().map_or(Ok(()), |choices| set_choices(tx, caller, Some(id), choices.clone()))
}

/// The user's own words about what workers run on, as the end of a message to the leader.
pub(crate) fn advice(tx: &Tx<'_>, id: ProjectId) -> Result<String> {
    let note = choices_in(tx.connection(), Some(id))?.note;
    Ok(note.map_or_else(String::new, |note| format!("\n\nThe user about harnesses and models: {note}")))
}

/// Starts the merges that are possible now. Only [`crate::ProjectsService`] tells the leader, because only it
/// knows whether everything so far was handled.
pub(crate) fn settle(tx: &mut Tx<'_>, id: ProjectId) -> Result<()> {
    let project = find(tx.connection(), id)?;
    go_on_merging(tx, &project)
}

/// Makes the agent the leader. It can't have another project.
pub(crate) fn appoint(tx: &mut Tx<'_>, project: ProjectId, agent: AgentId) -> Result<()> {
    let (now, theirs) = role(tx.connection(), agent)?;
    if theirs.is_some_and(|other| other != project) {
        return Err(Error::conflict("other_project", "The agent belongs to another project."));
    }
    if now == Role::Leader {
        return Err(Error::conflict("already_leader", "The agent leads the project already."));
    }
    if !is_active(tx.connection(), agent)? {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to work in."));
    }
    set_role(tx, agent, Role::Leader, Some(project))
}
