//! What a new agent can be set to, before its program has ever started. And which settings mean the same everywhere.

use std::collections::BTreeMap;

use huxflux_kernel::{MachineId, Result, setting_values};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::agents_harness_store;

/// What is known of a harness before an agent runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct HarnessSettings {
    pub harness: String,
    /// As in the settings of an agent. `currentValue` is from that other agent, so don't show it as chosen. Missing if
    /// no agent has used this harness yet: then start the chat without a choice, or with a model that the user types.
    pub offered: Option<Value>,
    /// Missing if `offered` is.
    pub from: Option<OfferedFrom>,
    pub known: KnownSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OfferedFrom {
    Machine,
    /// Nobody has used the harness on this machine. Its version or login can differ there, and with them the models.
    AnotherMachine,
}

/// Settings with the same meaning in every harness, whatever it calls them. So nobody has to guess from names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct KnownSettings {
    /// The agent makes a plan before it changes anything.
    pub plan: Option<KnownSetting>,
    /// Faster answers, which use up more.
    pub fast: Option<KnownSetting>,
}

/// Choose it like any other setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct KnownSetting {
    /// The ID of the setting.
    pub setting: String,
    pub on: Value,
    /// Missing if many values are not this one, such as all other modes. Then go back to what it was before.
    pub off: Option<Value>,
}

/// By the ID of the setting. `None` leaves it to the harness again.
pub(crate) type Changes = BTreeMap<String, Option<Value>>;

/// What the harness listed, as it is after these changes.
pub(crate) fn with_changes(offered: Option<Value>, changes: &Changes) -> Option<Value> {
    let mut offered = offered?;
    for setting in offered.as_array_mut().into_iter().flatten() {
        let change = setting.get("id").and_then(Value::as_str).and_then(|id| changes.get(id));
        let (Some(change), Some(setting)) = (change.cloned(), setting.as_object_mut()) else { continue };
        match change {
            Some(value) => setting.insert("currentValue".into(), value),
            None => setting.remove("currentValue"),
        };
    }
    Some(offered)
}

/// What there is to choose, without how the last agent was set.
pub(crate) fn choices(connection: &Connection, machine: MachineId, harness: &str) -> Result<Option<Value>> {
    let mut offered = agents_harness_store::offered_to_others(connection, machine, harness)?;
    for setting in offered.iter_mut().filter_map(Value::as_array_mut).flatten() {
        setting.as_object_mut().and_then(|setting| setting.remove("currentValue"));
    }
    Ok(offered)
}

/// Starts nothing to find out.
pub fn harness_settings(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
) -> Result<HarnessSettings> {
    let found = agents_harness_store::offered_anywhere(connection, machine, harness)?;
    let from = found.as_ref().map(|(_, is_here)| match is_here {
        true => OfferedFrom::Machine,
        false => OfferedFrom::AnotherMachine,
    });
    let offered = found.map(|(offered, _)| offered);
    let known = known(offered.as_ref());
    Ok(HarnessSettings { harness: harness.into(), offered, from, known })
}

pub(crate) fn known(offered: Option<&Value>) -> KnownSettings {
    let all = offered.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let first = |categories: &[&str], on: &[&str], off: &[&str]| {
        let category =
            |setting: &Value| setting.get("category").and_then(Value::as_str).map(ToOwned::to_owned);
        let fits = |setting: &&Value| category(setting).is_some_and(|own| categories.contains(&own.as_str()));
        all.iter().filter(fits).find_map(|setting| known_as(setting, on, off))
    };
    KnownSettings {
        plan: first(&["collaboration_mode", "mode"], &["plan"], &["default"]),
        fast: first(&["speed"], &["fast", "on"], &["off", "standard"]),
    }
}

fn known_as(setting: &Value, on: &[&str], off: &[&str]) -> Option<KnownSetting> {
    let id = setting.get("id")?.as_str()?.to_owned();
    if setting.get("options").is_none() {
        // Without a value, the user has just taken it back.
        let is_switch = setting.get("currentValue").is_none_or(Value::is_boolean);
        return is_switch.then_some(KnownSetting { setting: id, on: json!(true), off: Some(json!(false)) });
    }
    let values = setting_values(setting);
    let among = |wanted: &[&str]| {
        wanted.iter().find_map(|name| values.iter().find(|value| value.as_str() == Some(name)).copied())
    };
    let on = among(on)?.clone();
    // With others than these two, "default" is only one of many ways to work.
    let off = among(off).filter(|_| setting.get("category").and_then(Value::as_str) != Some("mode"));
    Some(KnownSetting { setting: id, on, off: off.cloned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(id: &str, category: &str, values: &[&str]) -> Value {
        let options: Vec<Value> = values.iter().map(|value| json!({ "value": value })).collect();
        json!({ "id": id, "category": category, "type": "select", "options": options })
    }

    fn found(setting: &str, on: Value, off: Option<Value>) -> KnownSetting {
        KnownSetting { setting: setting.into(), on, off }
    }

    #[test]
    fn plan_and_fast_are_found_in_what_the_known_harnesses_list() {
        let switch = json!({ "id": "fast", "category": "speed", "type": "boolean", "currentValue": false });
        let claude = json!([select("mode", "mode", &["default", "acceptEdits", "plan"]), switch]);
        let all = known(Some(&claude));
        assert_eq!(all.plan, Some(found("mode", json!("plan"), None)));
        assert_eq!(all.fast, Some(found("fast", json!(true), Some(json!(false)))));

        let codex = json!([
            select("mode", "mode", &["read-only", "auto"]),
            select("collaboration_mode", "collaboration_mode", &["default", "plan"]),
            select("fast-mode", "speed", &["off", "fast", "ultrafast"]),
        ]);
        let all = known(Some(&codex));
        assert_eq!(all.plan, Some(found("collaboration_mode", json!("plan"), Some(json!("default")))));
        assert_eq!(all.fast, Some(found("fast-mode", json!("fast"), Some(json!("off")))));
        let as_words = json!([select("fast", "speed", &["off", "on"])]);
        assert_eq!(known(Some(&as_words)).fast, Some(found("fast", json!("on"), Some(json!("off")))));
    }

    #[test]
    fn a_name_alone_is_no_meaning() {
        let others = json!([
            select("model", "model", &["fast", "plan"]),
            select("plan", "other", &["plan"]),
            select("speed", "speed", &["turbo"]),
            { "id": "fast" },
            "fast",
        ]);
        assert_eq!(known(Some(&others)), KnownSettings::default());
        assert_eq!(known(None), KnownSettings::default());
        assert_eq!(known(Some(&json!("x"))), KnownSettings::default());
    }
}
