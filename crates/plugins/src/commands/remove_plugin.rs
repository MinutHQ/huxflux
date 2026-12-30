use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Audience, add_tools};

use crate::{plugins_id::PluginId, plugins_model::not_found, plugins_reactions::topic, plugins_store};

/// Forgets it with its keys. Its program ends, and then its files and what it saved are deleted.
pub fn remove_plugin(tx: &mut Tx<'_>, caller: Caller, id: &PluginId) -> Result<()> {
    caller.require_user()?;
    plugins_store::plugin(tx.connection(), id)?.ok_or_else(not_found)?;
    add_tools(tx, id.as_str(), &[], Audience::default())?;
    plugins_store::remove(tx.connection(), id)?;
    let (kind, data) = ("plugin.removed", serde_json::json!({}));
    tx.publish(NewEvent { topic: topic(id), kind, actor: None, data })
}
