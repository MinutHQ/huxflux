use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    plugins_id::PluginId,
    plugins_model::{PluginChange, not_found},
    plugins_reactions::apply,
    plugins_store,
};

/// Turns it on, off or on again, chooses who gets its tools, and gives it keys and the address of a code host.
pub fn change_plugin(tx: &mut Tx<'_>, caller: Caller, id: &PluginId, change: &PluginChange) -> Result<()> {
    caller.require_user()?;
    let mut plugin = plugins_store::plugin(tx.connection(), id)?.ok_or_else(not_found)?;
    let known: Vec<_> = [&plugin.current, &plugin.waiting]
        .into_iter()
        .flatten()
        .flat_map(|copy| copy.manifest.permissions.secrets.clone())
        .collect();
    if let Some(address) = change.address.clone()
        && plugin.move_to(address)?
    {
        // What was meant for one host may never reach another.
        plugins_store::forget_secrets(tx.connection(), id)?;
        plugin.start_again();
    }
    for (name, value) in &change.secrets {
        if value.is_some() && !known.contains(name) {
            let text = format!("This plugin doesn't ask for {name}.");
            return Err(Error::invalid("unknown_secret", text));
        }
        let value = value.as_ref().map(huxflux_kernel::ApiKey::reveal);
        plugins_store::save_secret(tx.connection(), id, name, value)?;
    }
    if !change.secrets.is_empty() {
        plugin.start_again();
    }
    if let Some(on) = change.on {
        if on && plugin.current.is_none() {
            return Err(Error::conflict("not_approved", "Approve this plugin first."));
        }
        plugin.is_on = on;
        plugin.start_again();
    }
    plugin.audience = change.audience.unwrap_or(plugin.audience);
    apply(tx, &plugin)
}
