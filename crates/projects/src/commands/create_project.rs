use huxflux_agents::{NewAgent, create_agent};
use huxflux_kernel::{Error, ProjectId, Result};
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::set_access;
use huxflux_store::Tx;

use crate::{
    projects_flow::{advice, appoint, save, set_rules},
    projects_model::{
        NewLeader, NewProject, ProjectChange, ProjectLeader, ProjectRecord, ProjectState, check_content,
    },
    projects_store::{self, Urgency},
};

/// Starts a project with a new or existing agent as its leader, which gets the goal as a message.
pub fn create_project(tx: &mut Tx<'_>, caller: Caller, new: NewProject) -> Result<ProjectId> {
    caller.require_user()?;
    let id = ProjectId::generate();
    set_access(tx, caller, Scope::Project(id), new.access)?;
    let leader = match new.leader {
        ProjectLeader::Agent { agent } => agent,
        ProjectLeader::New(NewLeader { harness, machine, repository, base, settings }) => {
            let name = Some(new.name.clone());
            let project = None;
            let direct = false;
            let access = new.access;
            let agent = NewAgent {
                name,
                message: None,
                harness,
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
                    set_access(tx, caller, Scope::Agent(agent), None)?;
                    agent
                }
                Attempted::NotAllowed(_) => {
                    return Err(Error::denied("not_allowed", "The policy doesn't allow this."));
                }
            }
        }
    };
    let project = check_content(ProjectRecord {
        id,
        name: new.name,
        goal: new.goal,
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
    set_rules(tx, caller, id, &rules)?;
    let note = advice(tx, id)?;
    let text = format!("You lead the project \"{}\" now.\n\n{}\n\n{next}{note}", project.name, project.goal);
    projects_store::save_project(tx.connection(), &project)?;
    projects_store::add_news(tx.connection(), id, "project", &text, Urgency::Now)?;
    save(tx, caller, &project, "project.created")?;
    Ok(id)
}
