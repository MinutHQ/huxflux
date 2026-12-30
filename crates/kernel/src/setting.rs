//! What a coding agent can be set to, in the form in which it lists that itself: ACP's `configOptions`.

use serde_json::Value;

use crate::{Error, Result};

/// Finds a setting by its ID, or else by its category.
pub fn find_setting<'a>(offered: &'a Value, name: &str) -> Result<&'a Value> {
    let all = offered.as_array().map(Vec::as_slice).unwrap_or_default();
    let by =
        |field: &str| all.iter().find(|setting| setting.get(field).and_then(Value::as_str) == Some(name));
    by("id").or_else(|| by("category")).ok_or_else(|| {
        Error::not_found("unknown_setting", format!("This agent has no setting called {name}."))
    })
}

/// Returns the setting's ID if it can have this value.
pub fn check_setting(offered: &Value, name: &str, value: &Value) -> Result<String> {
    let setting = find_setting(offered, name)?;
    let fits = match setting.get("options") {
        Some(options) => has_value(options, value),
        None => value.is_boolean(),
    };
    if !fits {
        return Err(Error::invalid("invalid_setting", format!("{name} can't be set to {value}.")));
    }
    Ok(setting.get("id").and_then(Value::as_str).unwrap_or(name).to_owned())
}

/// Options can be in groups, which have `options` of their own.
fn has_value(options: &Value, value: &Value) -> bool {
    let options = options.as_array().map(Vec::as_slice).unwrap_or_default();
    options.iter().any(|option| match option.get("options") {
        Some(group) => {
            group.as_array().is_some_and(|group| group.iter().any(|o| o.get("value") == Some(value)))
        }
        None => option.get("value") == Some(value),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_can_be_in_groups() {
        let options = json!([{ "group": "a", "options": [{ "value": "x" }] }, { "group": "b", "options": [{ "value": "y" }] }]);
        let settings = json!([{ "id": "model", "options": options }]);
        assert_eq!(check_setting(&settings, "model", &json!("y")).unwrap(), "model");
        assert_eq!(check_setting(&settings, "model", &json!("a")).unwrap_err().code(), "invalid_setting");
    }

    #[test]
    fn an_id_goes_before_a_category_and_a_switch_is_on_or_off() {
        let settings = json!([
            { "id": "fast", "category": "speed" },
            { "id": "speed", "options": [{ "value": "high" }] },
            { "id": "how", "category": "mode", "options": [{ "value": "plan" }] },
        ]);
        assert_eq!(check_setting(&settings, "speed", &json!("high")).unwrap(), "speed");
        assert_eq!(check_setting(&settings, "mode", &json!("plan")).unwrap(), "how");
        assert_eq!(check_setting(&settings, "fast", &json!(true)).unwrap(), "fast");
        assert_eq!(check_setting(&settings, "fast", &json!("on")).unwrap_err().code(), "invalid_setting");
        for nothing in [json!([]), Value::Null] {
            let error = check_setting(&nothing, "mode", &json!("plan")).unwrap_err();
            assert_eq!(error.code(), "unknown_setting");
        }
    }
}
