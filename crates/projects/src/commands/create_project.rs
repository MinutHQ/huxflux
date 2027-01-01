use huxflux_access::{Rights, rights};
use huxflux_agents::{Choices, NewAgent, create_agent, tokens_of_connection};
use huxflux_kernel::{Error, Link, ProjectId, Result};
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::set_access;
use huxflux_store::Tx;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{advice, appoint, save, set_rules},
    projects_model::{
        NewLeader, NewProject, ProjectChange, ProjectLeader, ProjectRecord, ProjectState, check_content,
    },
    projects_store::{self, Urgency},
};

/// What an outside agent can ask for. Its rules are the ones that apply to all projects.
fn check_outside(new: &NewProject, rights: &Rights, tokens_left: u64) -> Result<()> {
    if !rights.projects {
        return Err(Error::denied("projects_not_allowed", "You may start workers, but no projects."));
    }
    let has_rules = new.preset.is_some()
        || new.access.is_some()
        || !new.gates.is_empty()
        || new.choices != Choices::default();
    if has_rules || matches!(new.leader, ProjectLeader::Agent { .. }) {
        return Err(Error::denied("user_only", "Only the user can choose the rules of a project."));
    }
    // Without limits, its leader would ask the user for some.
    if new.workers.is_none_or(|workers| workers > rights.workers) {
        let text = format!("Say how many workers it can have at once, at most {}.", rights.workers);
        return Err(Error::denied("too_many_workers", text));
    }
    if new.tokens.is_none_or(|tokens| tokens > tokens_left) {
        let text = format!("Say how many tokens it can use, at most {tokens_left}.");
        return Err(Error::denied("too_many_tokens", text));
    }
    Ok(())
}

/// Starts a project with a new or existing agent as its leader, which gets the goal as a message.
pub fn create_project(tx: &mut Tx<'_>, caller: Caller, mut new: NewProject) -> Result<ProjectId> {
    let own_access = new.access;
    if let Caller::Outside(connection) = caller {
        let rights = rights(tx.connection(), connection)?;
        let left = rights.tokens.saturating_sub(tokens_of_connection(tx.connection(), connection)?.new);
        check_outside(&new, &rights, left)?;
        new.access = Some(rights.access);
    } else {
        caller.require_user()?;
    }
    let id = ProjectId::generate();
    // For an outside agent too, the user has chosen this.
    set_access(tx, Caller::User, Scope::Project(id), new.access)?;
    let leader = match new.leader {
        ProjectLeader::Agent { agent } => agent,
        ProjectLeader::New(NewLeader { harness, account, machine, repository, base, settings }) => {
            let name = Some(new.name.clone());
            let project = None;
            let direct = false;
            let access = own_access;
            let agent = NewAgent {
                name,
                message: None,
                harness,
                account,
                machine,
                repository,
                base,
                project,
                direct,
                settings,
                access,
            };
            match create_agent(tx, caller, agent)? {
                // It was needed to check the machine. From here on, it follows its project.
                Attempted::Done(agent) => {
                    set_access(tx, Caller::User, Scope::Agent(agent), None)?;
                    agent
                }
                Attempted::NotAllowed(_) => {
                    return Err(Error::denied("not_allowed", "The policy doesn't allow this."));
                }
            }
        }
    };
    let link = Link::given_or_in(new.link.as_deref(), &new.goal)?;
    let project = check_content(ProjectRecord {
        id,
        name: new.name,
        goal: new.goal,
        link: link.map(|link| link.url),
        state: if new.workers.is_some() { ProjectState::Active } else { ProjectState::Draft },
        leader,
        workers: new.workers,
        tokens: new.tokens,
        preset: new.preset,
        proposal: None,
        proposed_at_ms: None,
        warned: None,
        reached: None,
        created_by: caller.name(),
        created_at_ms: tx.now().as_millisecond(),
    })?;
    appoint(tx, id, leader)?;
    let next = match project.workers {
        Some(_) => format!("Limits: {}.", project.limits()),
        None => "Look at what it needs, plan it with `save_task`, and propose the limits with \
                 `start_project`. Workers can start once the user has approved them."
            .into(),
    };
    let rules = ProjectChange {
        preset: new.preset,
        gates: Some(new.gates),
        choices: Some(new.choices),
        ..ProjectChange::default()
    };
    // An outside agent has none, which was checked.
    set_rules(tx, Caller::User, id, &rules)?;
    let note = advice(tx, id)?;
    let text = format!("You lead the project \"{}\" now.\n\n{}\n\n{next}{note}", project.name, project.goal);
    projects_store::save_project(tx.connection(), &project)?;
    projects_store::add_news(tx.connection(), id, "project", &text, Urgency::Now)?;
    save(tx, caller, &project, ProjectEvent::Created)?;
    Ok(id)
}
