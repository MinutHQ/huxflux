use huxflux_kernel::{Error, Result};
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::add_tools;

use crate::{
    plugins_events::PluginEvent, plugins_id::PluginId, plugins_manifest::Manifest, plugins_model::Record,
    plugins_store,
};

/// Events about any plugin start with this.
pub const TOPIC: &str = "plugin:";

pub(crate) fn topic(id: &PluginId) -> String {
    format!("{TOPIC}{id}")
}

/// Saves a plugin with everything that follows from it. Agents keep its tools while it is on, also if it fails.
pub(crate) fn apply(tx: &mut Tx<'_>, plugin: &Record) -> Result<()> {
    let on = plugin.approved().filter(|_| plugin.is_on).map(|copy| copy.manifest);
    if let Some(manifest) = &on {
        only_one(tx, manifest)?;
    }
    let tools = on.as_ref().map(|manifest| manifest.tools.as_slice()).unwrap_or_default();
    add_tools(tx, plugin.id.as_str(), tools, plugin.audience)?;
    plugins_store::save(tx.connection(), plugin)?;
    let Record { is_on, is_running, ref problem, .. } = *plugin;
    let happened = PluginEvent::Changed { is_on, is_running, problem: problem.clone() };
    tx.publish(NewEvent::new(topic(&plugin.id), None, &happened)?)
}

/// Two plugins can't answer for the same code host or add an agent with the same name.
fn only_one(tx: &Tx<'_>, new: &Manifest) -> Result<()> {
    let host = |manifest: &Manifest| manifest.code_host.as_ref().map(|entry| entry.address.id());
    let named = |manifest: &Manifest| {
        let names = manifest.harnesses.iter().filter_map(|entry| entry.get("name").cloned());
        names.collect::<Vec<_>>()
    };
    let others = plugins_store::plugins(tx.connection())?.into_iter();
    for other in others.filter(|other| other.is_on && other.id != new.id).filter_map(|other| other.approved())
    {
        let same_host = host(new).is_some() && host(new) == host(&other.manifest);
        if same_host || named(new).iter().any(|name| named(&other.manifest).contains(name)) {
            let text = format!("{} already does this. Turn it off first.", other.manifest.name);
            return Err(Error::conflict("plugin_twice", text));
        }
    }
    Ok(())
}
