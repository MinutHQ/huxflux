use std::{fmt, str::FromStr};

use huxflux_kernel::{Error, Result};
use serde::{Deserialize, Serialize};

const MAX_PART: usize = 40;

/// Such as `acme.notes`: who made it, and its name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(String);

impl PluginId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Starts the names of its tools, such as `notes_` for `acme.notes`.
    pub(crate) fn tool_prefix(&self) -> String {
        let name = self.0.split_once('.').map_or(self.0.as_str(), |(_, name)| name);
        format!("{}_", name.replace('-', "_"))
    }

    /// Starts the names of its coding agents, such as `acme-notes`. No built-in one has a name like that.
    pub(crate) fn harness_prefix(&self) -> String {
        self.0.replace('.', "-")
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PluginId {
    type Err = Error;

    /// It becomes the name of a folder.
    fn from_str(text: &str) -> Result<Self> {
        let is_part = |part: &str, more: &[char]| {
            let is_known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || more.contains(&c);
            (1..=MAX_PART).contains(&part.len()) && part.chars().all(is_known)
        };
        match text.split_once('.') {
            Some((maker, name)) if is_part(maker, &[]) && is_part(name, &['-']) => Ok(Self(text.into())),
            _ => {
                let text = format!("\"{text}\" is not an ID. Use a-z, 0-9 and -, such as acme.notes.");
                Err(Error::invalid("invalid_plugin", text))
            }
        }
    }
}

impl TryFrom<String> for PluginId {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> Self {
        id.0
    }
}
