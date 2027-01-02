use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, Result, check_setting, find_setting};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use serde_json::Value;

use crate::{
    agents_choices::category_of, agents_choices_store::save_reason, agents_harness_store,
    agents_model::agent_not_found, agents_reactions::settings_changed, agents_store,
};

/// Applies from the next turn. `None` leaves a setting to the harness again. What the hub can't check yet, the
/// machine does: the turn fails rather than run with something else.
pub fn set_settings(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    changes: BTreeMap<String, Option<Value>>,
) -> Result<()> {
    caller.require_user()?;
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let offered = agents_harness_store::offered(tx.connection(), id, &agent.harness)?;
    if changes.keys().any(|name| category_of(offered.as_ref(), name).is_some()) {
        save_reason(tx.connection(), id, None)?;
    }
    apply_settings(tx, caller, id, changes)
}

pub(crate) fn apply_settings(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    changes: BTreeMap<String, Option<Value>>,
) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let offered = agents_harness_store::offered(tx.connection(), id, &agent.harness)?;
    let mut settings = agent.settings.clone();
    let mut chosen = Vec::new();
    let mut unreported = agents_harness_store::unreported(tx.connection(), id, &agent.harness)?;
    for (name, value) in changes {
        let own_id = offered.as_ref().and_then(|offered| id_of(offered, &name));
        // Also under its other name, or the two could contradict each other.
        settings.retain(|other, _| {
            let id = offered.as_ref().and_then(|offered| id_of(offered, other));
            *other != name && (id.is_none() || id != own_id)
        });
        if let Some(own_id) = own_id {
            unreported.insert(own_id.into(), value.clone());
        }
        if let Some(value) = value {
            let name = own_id.map_or(name, ToOwned::to_owned);
            settings.insert(name.clone(), value);
            chosen.push(name);
        }
    }
    if let Some(offered) = &offered {
        chosen.iter().try_for_each(|name| check(offered, &settings, name))?;
    }
    if settings == agent.settings {
        return Ok(());
    }
    agents_harness_store::save_settings(tx.connection(), id, &agent.harness, &settings)?;
    agents_harness_store::save_unreported(tx.connection(), id, &agent.harness, &unreported)?;
    settings_changed(tx, id, Some(caller))
}

fn id_of<'a>(offered: &'a Value, name: &str) -> Option<&'a str> {
    find_setting(offered, name).ok()?.get("id")?.as_str()
}

fn check(offered: &Value, settings: &BTreeMap<String, Value>, name: &str) -> Result<()> {
    // One that is still to be applied can change what the others offer, such as a model its modes.
    let may_change = settings.iter().any(|(other, value)| {
        let current = find_setting(offered, other).ok().and_then(|setting| setting.get("currentValue"));
        other != name && current.is_some_and(|current| current != value)
    });
    match settings.get(name) {
        Some(value) if !may_change => check_setting(offered, name, value).map(drop),
        _ => Ok(()),
    }
}
