use huxflux_kernel::{ProjectId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_choices::{Choices, check_choices},
    agents_choices_store::save_choices,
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
    tx.publish(NewEvent {
        topic: project.map_or_else(|| "choices".into(), |project| format!("project:{project}")),
        kind: "choices.changed",
        actor: Some(caller.name()),
        data: serde_json::to_value(choices)?,
    })
}
