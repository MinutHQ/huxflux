use std::collections::BTreeMap;

use huxflux_kernel::Result;
use huxflux_protocol::Host;
use rusqlite::Connection;

use crate::{
    plugins_id::PluginId,
    plugins_manifest::Manifest,
    plugins_model::{Plugin, PluginCopy, Record, not_found},
    plugins_store,
};

/// A plugin whose program should run.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Runnable {
    pub(crate) id: PluginId,
    pub(crate) revision: u64,
    pub(crate) copy: PluginCopy,
    pub(crate) secrets: BTreeMap<String, String>,
    /// The place of a code host that the user named. It can be in their own network.
    pub(crate) named: Option<Host>,
}

pub fn plugins(connection: &Connection) -> Result<Vec<Plugin>> {
    let records = plugins_store::plugins(connection)?;
    records.into_iter().map(|record| shown(connection, record)).collect()
}

pub fn plugin(connection: &Connection, id: &PluginId) -> Result<Plugin> {
    shown(connection, plugins_store::plugin(connection, id)?.ok_or_else(not_found)?)
}

fn shown(connection: &Connection, record: Record) -> Result<Plugin> {
    let secrets: Vec<_> = plugins_store::secrets(connection, &record.id)?.into_keys().collect();
    Ok(record.shown(&secrets))
}

pub(crate) fn runnable(connection: &Connection) -> Result<Vec<Runnable>> {
    let mut found = Vec::new();
    for record in plugins_store::plugins(connection)? {
        let mut secrets = plugins_store::secrets(connection, &record.id)?;
        let given: Vec<_> = secrets.keys().cloned().collect();
        if !record.is_on || !record.missing(&given).is_empty() {
            continue;
        }
        let Some(copy) = record.approved().filter(|copy| copy.manifest.server.is_some()) else { continue };
        // One from an earlier version is kept, but not given to this one.
        secrets.retain(|name, _| copy.manifest.permissions.secrets.contains(name));
        let host = copy.manifest.code_host.as_ref().map(|entry| &entry.address);
        let named = host.filter(|host| record.address.as_ref() == Some(host)).map(|host| host.host().clone());
        found.push(Runnable { id: record.id, revision: record.revision, copy, secrets, named });
    }
    Ok(found)
}

/// What the plugins that are on add, whether their programs run at this moment or not.
pub fn plugins_on(connection: &Connection) -> Result<Vec<Manifest>> {
    let on = plugins_store::plugins(connection)?.into_iter().filter(|record| record.is_on);
    Ok(on.filter_map(|record| record.approved()).map(|copy| copy.manifest).collect())
}

/// Those that kept failing: ID, name and why.
pub fn turned_off(connection: &Connection) -> Result<Vec<(PluginId, String, String)>> {
    let off = plugins_store::plugins(connection)?.into_iter().filter(|record| !record.is_on);
    Ok(off.filter_map(|record| Some((record.id, record.current?.manifest.name, record.problem?))).collect())
}

/// The folders that are in use, by plugin.
pub(crate) fn copies(connection: &Connection) -> Result<BTreeMap<String, Vec<String>>> {
    let folders = |record: Record| {
        let copies = [record.current, record.waiting].into_iter().flatten().map(|copy| copy.copy);
        (record.id.into(), copies.collect())
    };
    Ok(plugins_store::plugins(connection)?.into_iter().map(folders).collect())
}
