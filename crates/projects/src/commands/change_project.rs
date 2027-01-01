use huxflux_kernel::{Link, ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    projects_events::ProjectEvent,
    projects_flow::{find, save, set_rules},
    projects_model::{ProjectChange, check_content},
    projects_store::{self, Urgency},
};

/// Only a new goal is worth waking the leader. It hears about new limits with the next news.
pub fn change_project(tx: &mut Tx<'_>, caller: Caller, id: ProjectId, change: &ProjectChange) -> Result<()> {
    caller.require_user()?;
    let before = find(tx.connection(), id)?;
    let mut project = check_content(before.clone().changed(change))?;
    if let Some(link) = &change.link {
        project.link = Link::given_or_in(Some(link), "")?.map(|link| link.url);
    }
    if project == before && change.preset.is_none() && change.gates.is_none() && change.choices.is_none() {
        return Ok(());
    }
    if project.goal != before.goal {
        let text = format!("The user changed the goal of the project: {}", project.goal);
        projects_store::add_news(tx.connection(), id, "goal", &text, Urgency::Now)?;
        project.reached = None;
    }
    if project.limits() != before.limits() {
        let text = format!("The user changed the limits: {}.", project.limits());
        projects_store::add_news(tx.connection(), id, "limits", &text, Urgency::WithOthers)?;
    }
    if change.choices.is_some() {
        let text = "The user changed what your workers can run on. See `get_project` with `choices`.";
        projects_store::add_news(tx.connection(), id, "choices", text, Urgency::WithOthers)?;
    }
    set_rules(tx, caller, id, change)?;
    save(tx, caller, &project, ProjectEvent::Changed)
}
