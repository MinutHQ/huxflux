use huxflux_kernel::{ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    projects_events::ProjectEvent, projects_flow::find, projects_model::ProjectRecord, projects_store,
};

/// Keeps a project at the top of lists, on all devices, whoever leads it. Pinning it again doesn't change its place.
pub fn pin_project(tx: &mut Tx<'_>, caller: Caller, id: ProjectId, is_pinned: bool) -> Result<()> {
    caller.require_user()?;
    let project = find(tx.connection(), id)?;
    if project.pinned_at_ms.is_some() == is_pinned {
        return Ok(());
    }
    let pinned_at_ms = is_pinned.then(|| tx.now().as_millisecond());
    projects_store::save_project(tx.connection(), &ProjectRecord { pinned_at_ms, ..project })?;
    let event = ProjectEvent::PinnedChanged { pinned_at_ms };
    tx.publish(NewEvent::new(format!("project:{id}"), Some(caller.name()), &event)?)
}
