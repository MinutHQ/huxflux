use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Replaces the coding agents that plugins added.
pub const SET_HARNESSES: &str = "set_harnesses";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetHarnesses {
    /// Entries as in the settings of a machine, which checks them.
    pub harnesses: Vec<Value>,
}
