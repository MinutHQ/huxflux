use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    plugins_id::PluginId,
    plugins_model::{PluginCopy, Record},
    plugins_reactions::apply,
    plugins_store,
};

/// Adds a plugin, or updates the one with the same ID. It waits for approval if it is new or asks for more.
pub fn add_plugin(tx: &mut Tx<'_>, caller: Caller, new: PluginCopy) -> Result<PluginId> {
    caller.require_user()?;
    let id = new.manifest.id.clone();
    let known = plugins_store::plugin(tx.connection(), &id)?;
    let mut plugin = known.unwrap_or_else(|| Record::new(id.clone()));
    plugin.receive(new);
    apply(tx, &plugin)?;
    Ok(id)
}
