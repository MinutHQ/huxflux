use huxflux_agents::check_planned;
use huxflux_kernel::{Error, Link, ProjectId, Result};
use huxflux_policy::{Action, Attempted, Caller, Decision, Level, level_for};
use huxflux_store::Tx;
use huxflux_tools::role;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{appoint, save},
    projects_model::{ProjectRecord, ProjectState},
    projects_proposal::{Proposal, check_proposal},
    projects_store::{self, Urgency},
};

/// An agent's proposal: a project that it wants to lead, or other limits for the one it leads.
///
/// Nothing changes until the user has answered, unless the policy lets agents start projects with limits.
pub fn start_project(
    tx: &mut Tx<'_>,
    caller: Caller,
    proposal: &Proposal,
) -> Result<Attempted<(ProjectId, ProjectState)>> {
    let Caller::Agent(subject) = caller else {
        return Err(Error::denied("agents_only", "Create a project and say who leads it."));
    };
    let proposal = check_proposal(proposal)?;
    proposal.uses.iter().try_for_each(|one| check_planned(tx, subject.agent, &one.choice))?;
    let now = tx.now().as_millisecond();
    if let Some(project) = projects_store::led_by(tx.connection(), subject.agent)? {
        if project.state == ProjectState::Closed {
            return Err(Error::conflict("project_closed", "The user has closed the project."));
        }
        let project = ProjectRecord { proposal: Some(proposal), proposed_at_ms: Some(now), ..project };
        save(tx, caller, &project, ProjectEvent::Changed)?;
        return Ok(Attempted::Done((project.id, project.state)));
    }
    if role(tx.connection(), subject.agent)?.1.is_some() {
        return Err(Error::conflict("other_project", "You already work in a project. Ask its leader."));
    }
    let level = level_for(tx.connection(), subject, Action::StartProject)?;
    if level == Level::Never {
        return Ok(Attempted::NotAllowed(Decision::Denied));
    }
    let at_once = level == Level::Always && proposal.tokens.is_some();
    let project = ProjectRecord {
        id: ProjectId::generate(),
        name: proposal.name.clone(),
        goal: proposal.goal.clone(),
        link: Link::given_or_in(None, &proposal.goal)?.map(|link| link.url),
        state: if at_once { ProjectState::Active } else { ProjectState::Draft },
        leader: subject.agent,
        workers: at_once.then_some(proposal.workers),
        tokens: proposal.tokens.filter(|_| at_once),
        preset: None,
        proposal: (!at_once).then_some(proposal),
        proposed_at_ms: Some(now),
        warned: None,
        reached: None,
        pinned_at_ms: None,
        created_by: caller.name(),
        created_at_ms: now,
    };
    appoint(tx, project.id, subject.agent)?;
    if at_once {
        projects_store::save_project(tx.connection(), &project)?;
        // Agents see new tools only from their next turn on.
        let text =
            format!("The project is approved. Limits: {}. You can start workers now.", project.limits());
        projects_store::add_news(tx.connection(), project.id, "proposal", &text, Urgency::Now)?;
    }
    save(tx, caller, &project, ProjectEvent::Created)?;
    Ok(Attempted::Done((project.id, project.state)))
}
