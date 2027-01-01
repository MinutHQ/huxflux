use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tools::turn_tools;

use crate::{
    artifacts_model::ArtifactSettings,
    artifacts_sharing_store::{SavedSettings, save_settings},
    artifacts_tools::TOOL_NAMES,
    artifacts_worker::offer_data_tool,
};

/// What is already there stays, also if it is larger than the new limit.
pub fn set_artifact_settings(tx: &mut Tx<'_>, caller: Caller, new: &ArtifactSettings) -> Result<()> {
    caller.require_user()?;
    new.check()?;
    turn_tools(tx, &TOOL_NAMES, new.tools)?;
    offer_data_tool(tx)?;
    let ArtifactSettings { max_mb, hidden, name, .. } = new.clone();
    save_settings(tx.connection(), &SavedSettings { max_mb, hidden, name: name.trim().into() })
}
