use std::time::Duration;

use huxflux_kernel::{Error, NotificationId, Result};
use huxflux_notifications::{Address, Content, Failure, Way};
use huxflux_plugins::{Fault, Manifest, PluginId, Plugins};
use serde_json::{Map, Value, json};

/// A bit shorter than notifications wait for any way.
const PATIENCE: Duration = Duration::from_secs(7);
/// Of each field that the user fills in.
const MAX_FIELD: usize = 2000;

/// Sends notifications through a plugin, whose ID is the name of the way.
pub(crate) struct PluginWay {
    id: PluginId,
    fields: Vec<String>,
    plugins: Plugins,
}

impl PluginWay {
    pub(crate) fn new(manifest: &Manifest, plugins: &Plugins) -> Option<Self> {
        let fields = manifest.notifications.as_ref()?.fields.clone();
        Some(Self { id: manifest.id.clone(), fields, plugins: plugins.clone() })
    }
}

#[async_trait::async_trait]
impl Way for PluginWay {
    fn name(&self) -> &str {
        self.id.as_str()
    }

    fn is_for_apps(&self) -> bool {
        false
    }

    /// Without asking the plugin, so a device can also be added while it restarts.
    fn accept(&self, address: Value) -> Result<Address> {
        let mut saved = Map::new();
        for field in &self.fields {
            let text = address.get(field).and_then(Value::as_str).unwrap_or_default().trim();
            if text.is_empty() || text.len() > MAX_FIELD {
                let text = format!("This way needs \"{field}\", with at most {MAX_FIELD} characters.");
                return Err(Error::invalid("invalid_address", text));
            }
            saved.insert(field.clone(), text.into());
        }
        Ok(Address { saved: saved.into(), secret: None })
    }

    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let later = |message, after_ms| Failure::Later { message, after_ms };
        let content = serde_json::to_value(content).map_err(|error| later(error.to_string(), None))?;
        let params = json!({ "id": id, "address": address, "content": content });
        match self.plugins.request(&self.id, "notifications/send", params, PATIENCE).await {
            Ok(_) => Ok(()),
            Err(Fault::Refused { message, data, .. }) => {
                Err(match data.get("kind").and_then(Value::as_str) {
                    Some("gone") => Failure::Gone,
                    Some("later") => later(message, data.get("after_ms").and_then(Value::as_i64)),
                    _ => Failure::Refused { message },
                })
            }
            Err(fault @ (Fault::Away | Fault::Lost)) => Err(later(fault.text(), None)),
        }
    }
}
