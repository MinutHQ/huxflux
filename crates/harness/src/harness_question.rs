use huxflux_kernel::Error;
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, Visitor},
};
use serde_json::{Value, json};

/// The request for a form, as the agent wrote it.
#[derive(Deserialize)]
struct Asked {
    params: Form,
}

#[derive(Deserialize)]
struct Form {
    #[serde(rename = "requestedSchema")]
    schema: Schema,
}

#[derive(Deserialize)]
struct Schema {
    properties: Names,
}

/// The names in an object, in the order in which they are written. `Value` forgets that.
struct Names(Vec<String>);

impl<'de> Deserialize<'de> for Names {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Names;

            fn expecting(&self, text: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                text.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Names, A::Error> {
                let mut names = Vec::new();
                while let Some((name, IgnoredAny)) = fields.next_entry()? {
                    names.push(name);
                }
                Ok(Names(names))
            }
        }
        from.deserialize_map(Reader)
    }
}

/// The fields of a form, in the order in which the agent means them to be shown.
pub(crate) fn field_order(request: &str) -> Vec<String> {
    serde_json::from_str(request).map_or_else(|_| Vec::new(), |Asked { params }| params.schema.properties.0)
}

/// A permission or a form that the agent waits for.
pub(crate) struct OpenQuestion {
    /// The ID that the agent gave its request.
    pub(crate) request: Value,
    /// Choices for a permission. A form has none.
    pub(crate) choices: Option<Vec<String>>,
}

impl OpenQuestion {
    pub(crate) fn cancelled(&self) -> Value {
        match self.choices {
            Some(_) => json!({ "outcome": { "outcome": "cancelled" } }),
            None => json!({ "action": "cancel" }),
        }
    }

    pub(crate) fn answered(&self, answer: &Value) -> huxflux_kernel::Result<Value> {
        let invalid = || Error::invalid("invalid_answer", "This answer doesn't fit the question.");
        match &self.choices {
            Some(choices) => {
                let choice = answer.get("choice").and_then(Value::as_str).ok_or_else(invalid)?;
                if !choices.iter().any(|known| known == choice) {
                    return Err(invalid());
                }
                Ok(json!({ "outcome": { "outcome": "selected", "optionId": choice } }))
            }
            None => match answer.get("content") {
                Some(content @ Value::Object(_)) => Ok(json!({ "action": "accept", "content": content })),
                Some(Value::Null) => Ok(json!({ "action": "decline" })),
                _ => Err(invalid()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_keep_the_order_of_the_agent() {
        let schema = r#"{"type":"object","properties":{"name":{"type":"string"},"age":{"properties":{"b":1}},"city":{}}}"#;
        let ask =
            |schema: &str| format!(r#"{{"id":1,"params":{{"mode":"form","requestedSchema":{schema}}}}}"#);
        assert_eq!(field_order(&ask(schema)), ["name", "age", "city"]);
        for strange in ["{}", "5", r#"{"properties":[]}"#] {
            assert!(field_order(&ask(strange)).is_empty(), "{strange}");
        }
        assert_eq!(field_order("nonsense"), Vec::<String>::new());
    }
}
