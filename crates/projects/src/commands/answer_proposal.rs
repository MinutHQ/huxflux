use huxflux_kernel::{Error, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{advice, find, save, set_rules},
    projects_model::{ProjectChange, ProjectRecord, ProjectState, check_content},
    projects_proposal::{Proposal, ProposalAnswer},
    projects_store::{self, Urgency},
};

/// The one question before a project starts, or before it gets more. The leader is told.
pub fn answer_proposal(tx: &mut Tx<'_>, caller: Caller, id: ProjectId, answer: ProposalAnswer) -> Result<()> {
    caller.require_user()?;
    let project = find(tx.connection(), id)?;
    let Some(Proposal { name, goal, workers, tokens, .. }) = project.proposal.clone() else {
        return Err(Error::conflict("no_proposal", "The leader hasn't proposed anything."));
    };
    let (project, text) = match answer {
        ProposalAnswer::Approve(change) => {
            let proposed = ProjectChange {
                name: Some(name),
                goal: Some(goal.clone()),
                workers: Some(workers),
                ..(*change).clone()
            };
            // Without a limit in the proposal there is none, also if there was one before.
            let approved = ProjectRecord { tokens, ..project.changed(&proposed) }.changed(&change);
            let state =
                if approved.state == ProjectState::Draft { ProjectState::Active } else { approved.state };
            set_rules(tx, caller, id, &change)?;
            let approved = check_content(ProjectRecord { state, proposal: None, reached: None, ..approved })?;
            let goal = if approved.goal == goal.trim() {
                String::new()
            } else {
                format!(" The user changed the goal: {}", approved.goal)
            };
            let note = advice(tx, id)?;
            let text = format!("The user approved your proposal. Limits: {}.{goal}{note}", approved.limits());
            (approved, text)
        }
        ProposalAnswer::Decline { comment } => {
            let comment = comment.map_or_else(String::new, |comment| format!(" {}", comment.trim()));
            let text = format!("The user did not approve your proposal.{comment}");
            (ProjectRecord { proposal: None, ..project }, text)
        }
    };
    projects_store::add_news(tx.connection(), id, "proposal", &text, Urgency::Now)?;
    save(tx, caller, &project, ProjectEvent::Changed)
}
