use std::collections::BTreeMap;

use huxflux_kernel::{Error, Result};
use serde::{Deserialize, Serialize};

/// How to start a program that speaks ACP. Plugins and the user's settings use the same format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    /// Used in settings and saved data, so it never changes.
    pub name: String,
    pub title: String,
    pub program: String,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
}

/// The harnesses on this machine.
#[derive(Clone, Debug)]
pub struct Harnesses(BTreeMap<String, Harness>);

impl Harnesses {
    pub fn built_in() -> Result<Self> {
        let mut harnesses = Self(BTreeMap::new());
        harnesses.add(include_str!("harnesses.json"))?;
        Ok(harnesses)
    }

    /// Adds a list in JSON. One with a known name replaces that one.
    pub fn add(&mut self, list: &str) -> Result<()> {
        let list: Vec<Harness> = serde_json::from_str(list)
            .map_err(|error| Error::invalid("invalid_harness", format!("The list of agents: {error}")))?;
        for harness in list {
            let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if harness.name.is_empty() || !harness.name.chars().all(is_plain) || harness.program.is_empty() {
                let text = format!("\"{}\" needs a program, and a name of a-z, 0-9 and -.", harness.name);
                return Err(Error::invalid("invalid_harness", text));
            }
            self.0.insert(harness.name.clone(), harness);
        }
        Ok(())
    }

    pub fn named(&self, name: &str) -> Result<&Harness> {
        self.0.get(name).ok_or_else(|| {
            Error::not_found("unknown_harness", format!("This machine has no agent called {name}."))
        })
    }

    pub fn all(&self) -> impl Iterator<Item = &Harness> {
        self.0.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_ones_are_valid() {
        let harnesses = Harnesses::built_in().unwrap();
        let names: Vec<_> = harnesses.all().map(|harness| harness.name.as_str()).collect();
        assert_eq!(names, ["antigravity", "claude", "codex", "gemini", "pi"]);
        // Without an exact version, a new release could change what runs without anyone noticing.
        for harness in harnesses.all().filter(|harness| harness.program == "npx") {
            let package = harness.arguments.last().unwrap();
            assert!(package.trim_start_matches('@').contains('@'), "{package}");
        }
    }

    #[test]
    fn a_list_can_add_and_replace() {
        let mut harnesses = Harnesses::built_in().unwrap();
        let list = r#"[{"name": "mine", "title": "Mine", "program": "mine"},
                       {"name": "codex", "title": "My Codex", "program": "my-codex"}]"#;
        harnesses.add(list).unwrap();
        assert_eq!(harnesses.named("mine").unwrap().title, "Mine");
        assert_eq!(harnesses.named("codex").unwrap().program, "my-codex");
        assert_eq!(harnesses.named("nope").unwrap_err().code(), "unknown_harness");
        for bad in [
            "{}",
            r#"[{"name": "a b", "title": "", "program": "x"}]"#,
            r#"[{"name": "a", "title": "", "program": ""}]"#,
            r#"[{"name": "a", "title": "", "program": "x", "argument": []}]"#,
        ] {
            assert_eq!(harnesses.add(bad).unwrap_err().code(), "invalid_harness", "{bad}");
        }
    }
}
