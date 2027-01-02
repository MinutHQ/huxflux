use huxflux_agents::cancel_message;
use huxflux_kernel::{AgentId, Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tasks::task_of;
use huxflux_tools::{Role, set_role};

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{appoint, find, save},
    projects_model::{ProjectRecord, ProjectState},
    projects_store::{self, Urgency},
};

/// Another agent takes over. The hub knows the plan and what happened, so nothing depends on the old leader.
pub fn set_leader(tx: &mut Tx<'_>, caller: Caller, id: ProjectId, agent: AgentId) -> Result<()> {
    caller.require_user()?;
    let project = find(tx.connection(), id)?;
    if project.state == ProjectState::Closed {
        return Err(Error::conflict("project_closed", "Open the project again first."));
    }
    appoint(tx, id, agent)?;
    let has_task = task_of(tx.connection(), project.leader)?.is_some();
    let now = if has_task { Role::WorkerWithTask } else { Role::Worker };
    set_role(tx, project.leader, now, Some(id))?;
    for message in projects_store::messages_on_their_way(tx.connection(), id)? {
        // If it is too late to take it back, both of them get it.
        if let Err(error) = cancel_message(tx, Caller::User, message) {
            tracing::info!("the old leader of {id} still gets a message: {error}");
        }
        projects_store::take_back_news(tx.connection(), &message.to_string(), true)?;
    }
    let text = format!(
        "You lead the project \"{}\" from now on.\n\n{}\n\nSee where it stands with `get_project` and \
         `list_tasks`.",
        project.name, project.goal
    );
    projects_store::add_news(tx.connection(), id, "project", &text, Urgency::Now)?;
    save(tx, caller, &ProjectRecord { leader: agent, ..project }, ProjectEvent::Changed)
}
