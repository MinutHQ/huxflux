use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    plugins_id::PluginId,
    plugins_model::{Approval, not_found},
    plugins_reactions::apply,
    plugins_store,
};

/// Lets it run and gives agents its tools. Only for exactly the version that the user was shown.
pub fn approve_plugin(tx: &mut Tx<'_>, caller: Caller, id: &PluginId, approval: &Approval) -> Result<()> {
    caller.require_user()?;
    let mut plugin = plugins_store::plugin(tx.connection(), id)?.ok_or_else(not_found)?;
    let before = plugin.host();
    plugin.approve(&approval.copy)?;
    if before.is_some() && before != plugin.host() {
        plugins_store::forget_secrets(tx.connection(), id)?;
    }
    plugin.audience = approval.audience.unwrap_or(plugin.audience);
    apply(tx, &plugin)
}
