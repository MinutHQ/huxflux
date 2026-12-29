use huxflux_kernel::{Error, Result};
use serde_json::{Value, json};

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

    pub(crate) fn answered(&self, answer: &Value) -> Result<Value> {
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
