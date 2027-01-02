//! The model and effort of an agent, for a list. All settings are in `agents_queries::settings`.

use std::collections::BTreeMap;

use huxflux_kernel::find_setting;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

/// What one setting is now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct InUse {
    /// By which the harness knows it.
    pub value: String,
    /// For people. The same as `value` if the harness has no name for it.
    pub name: String,
}

/// What the user chose counts before what the harness last had. `None` if neither is known.
pub(crate) fn in_use(
    offered: Option<&Value>,
    chosen: &BTreeMap<String, Value>,
    category: &str,
) -> Option<InUse> {
    let setting = offered.and_then(|offered| find_setting(offered, category).ok());
    let id = setting.and_then(|setting| setting.get("id")).and_then(Value::as_str);
    let value = id
        .and_then(|id| chosen.get(id))
        .or_else(|| chosen.get(category))
        .or_else(|| setting?.get("currentValue"))?
        .as_str()?;
    let name = setting.and_then(|setting| name_of(setting, value)).unwrap_or(value);
    Some(InUse { value: value.into(), name: name.into() })
}

/// Options can be in groups, which have `options` of their own.
fn name_of<'a>(setting: &'a Value, value: &str) -> Option<&'a str> {
    setting.get("options")?.as_array()?.iter().find_map(|option| {
        let is_it = option.get("value").and_then(Value::as_str) == Some(value);
        if is_it { option.get("name")?.as_str() } else { name_of(option, value) }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn model(offered: Option<&Value>, chosen: &Value) -> Option<(String, String)> {
        let chosen = serde_json::from_value(chosen.clone()).unwrap();
        in_use(offered, &chosen, "model").map(|model| (model.value, model.name))
    }

    #[test]
    fn a_choice_counts_before_what_the_harness_has() {
        let offered = json!([{ "id": "m", "category": "model", "currentValue": "s", "options": [
            { "value": "s", "name": "Small" },
            { "name": "More", "options": [{ "value": "l", "name": "Large" }, { "value": "x" }] },
        ] }]);
        let named = |value: &str, name: &str| Some((value.to_owned(), name.to_owned()));
        for (chosen, expected) in [
            (json!({}), named("s", "Small")),
            (json!({ "m": "l" }), named("l", "Large")),
            (json!({ "model": "l" }), named("l", "Large")),
            (json!({ "m": "x" }), named("x", "x")),
            (json!({ "m": "gone" }), named("gone", "gone")),
        ] {
            assert_eq!(model(Some(&offered), &chosen), expected, "{chosen}");
        }
        assert_eq!(model(None, &json!({ "model": "l" })), named("l", "l"));
        assert_eq!(model(None, &json!({})), None);
        assert_eq!(model(Some(&json!([])), &json!({})), None);
    }
}
