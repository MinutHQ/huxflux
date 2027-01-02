use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::remove_plugin::remove_plugin, plugins_id::PluginId, plugins_model::not_found,
    plugins_reactions::apply, plugins_store,
};

/// Forgets what waits for approval. The version that was approved earlier goes on.
pub fn decline_plugin(tx: &mut Tx<'_>, caller: Caller, id: &PluginId) -> Result<()> {
    caller.require_user()?;
    let mut plugin = plugins_store::plugin(tx.connection(), id)?.ok_or_else(not_found)?;
    if plugin.current.is_none() {
        return remove_plugin(tx, caller, id);
    }
    if plugin.waiting.take().is_none() {
        return Err(Error::conflict("nothing_waits", "Nothing waits for approval."));
    }
    apply(tx, &plugin)
}
