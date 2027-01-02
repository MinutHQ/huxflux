use huxflux_kernel::{ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_choices::{Choices, check_choices},
    agents_choices_store::save_choices,
    agents_events::AgentEvent,
};

/// What leaders can choose for their workers, in one project or everywhere. Workers keep what they have.
pub fn set_choices(
    tx: &mut Tx<'_>,
    caller: Caller,
    project: Option<ProjectId>,
    choices: Choices,
) -> Result<()> {
    caller.require_user()?;
    let choices = check_choices(choices)?;
    save_choices(tx.connection(), project, &choices)?;
    tx.publish(NewEvent::new(
        project.map_or_else(|| "choices".into(), |project| format!("project:{project}")),
        Some(caller.name()),
        &AgentEvent::ChoicesChanged(choices),
    )?)
}
