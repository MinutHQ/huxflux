use huxflux_kernel::{Error, Result};
use huxflux_store::Tx;

use crate::{
    commands::set_level::save,
    policy_levels::{Action, Preset, Scope},
    policy_model::Caller,
};

/// Sets every action to the preset's level.
pub fn apply_preset(tx: &mut Tx<'_>, caller: Caller, scope: Scope, preset: Preset) -> Result<()> {
    caller.require_user()?;
    if matches!(scope, Scope::Agent(_)) {
        return Err(Error::invalid("preset_scope", "A preset applies to a project or to the default."));
    }
    for action in Action::ALL {
        save(tx, caller, scope, *action, Some(preset.level(*action)))?;
    }
    Ok(())
}
