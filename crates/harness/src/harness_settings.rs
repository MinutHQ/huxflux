use huxflux_kernel::{Error, Result};
use serde_json::Value;

/// Finds a setting's ID by its ID or category, and checks the value.
pub(crate) fn find_setting(settings: &Value, name: &str, value: &Value) -> Result<String> {
    let all = settings.as_array().map(Vec::as_slice).unwrap_or_default();
    let by =
        |field: &str| all.iter().find(|setting| setting.get(field).and_then(Value::as_str) == Some(name));
    let setting = by("id").or_else(|| by("category")).ok_or_else(|| {
        Error::not_found("unknown_setting", format!("This agent has no setting called {name}."))
    })?;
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
        assert_eq!(find_setting(&settings, "model", &json!("y")).unwrap(), "model");
        assert_eq!(find_setting(&settings, "model", &json!("a")).unwrap_err().code(), "invalid_setting");
    }
}
