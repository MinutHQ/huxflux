//! `plugin.toml`: what a plugin is, what it adds and what it needs for that. Pure.

use std::collections::{BTreeMap, BTreeSet};

use huxflux_kernel::{Error, Result, check_name};
use huxflux_protocol::{Ability, Host};
use huxflux_tools::AddedTool;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    plugins_code_host::{CodeHostEntry, HostAddress},
    plugins_id::PluginId,
};

/// The version of the protocol between the hub and plugins.
pub const PROTOCOL: u32 = 1;

const MAX_TOOLS: usize = 20;
/// Of all its tools together. Every conversation that has them pays for this.
const MAX_TOOL_TEXT: usize = 12_000;
const MAX_VERSION: usize = 40;
const MAX_HELP: usize = 500;
/// A token is about four characters.
const TOKEN: usize = 4;
/// What an entry for a coding agent may say. The machine that uses it checks the rest.
const HARNESS_FIELDS: [&str; 11] = [
    "name",
    "title",
    "program",
    "arguments",
    "environment",
    "install",
    "sign_in",
    "accounts",
    "tools",
    "needs",
    "answer_tokens",
];

/// Everything here is known before the plugin runs, so the user can read it first, and agents keep the same tools while
/// the plugin is away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: PluginId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: String,
    pub protocol: u32,
    /// Not needed for a plugin that only adds coding agents.
    #[serde(default)]
    pub server: Option<Server>,
    #[serde(default)]
    pub permissions: Permissions,
    /// How the user gets each secret. `{address}` stands for that of the code host.
    #[serde(default)]
    pub about_secrets: BTreeMap<String, String>,
    #[serde(default)]
    pub tools: Vec<AddedTool>,
    /// It can send notifications.
    #[serde(default)]
    pub notifications: Option<Notifications>,
    #[serde(default)]
    pub harnesses: Vec<Map<String, Value>>,
    #[serde(default)]
    pub code_host: Option<CodeHostEntry>,
    #[serde(default)]
    pub sandboxes: Option<SandboxesEntry>,
}

/// It makes sandboxes at a cloud service, with the user's own account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxesEntry {
    /// Of the service.
    pub name: String,
    /// Only what the service holds by itself. The user hears about the rest.
    pub can: Vec<Ability>,
    /// The service ends each one after this long at the latest.
    pub longest_minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// A program in the plugin's folder starts with `./`. Any other is looked up in `PATH`.
    pub command: Vec<String>,
}

/// Everything its program can reach outside of its own two folders.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Permissions {
    pub network: Vec<Host>,
    /// Folders of the user, such as `~/notes`.
    pub read: Vec<String>,
    pub change: Vec<String>,
    /// Names of environment variables. The user gives their values.
    pub secrets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notifications {
    /// What the user has to say to be reached, such as `topic`.
    pub fields: Vec<String>,
}

fn invalid(text: impl Into<String>) -> Error {
    Error::invalid("invalid_plugin", text)
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self> {
        let wrong = |error: toml::de::Error| invalid(format!("plugin.toml: {error}"));
        // First, because everything else can differ in another version.
        let table: toml::Table = text.parse().map_err(wrong)?;
        let protocol = table.get("protocol").and_then(toml::Value::as_integer);
        if protocol.is_some_and(|protocol| protocol != i64::from(PROTOCOL)) {
            let text = "This plugin was made for another version of Huxflux. Look for a newer one of either.";
            return Err(Error::invalid("other_protocol", text));
        }
        let manifest: Self = toml::from_str(text).map_err(wrong)?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<()> {
        check_name(&self.name)?;
        if self.version.is_empty() || self.version.len() > MAX_VERSION {
            return Err(invalid("The plugin needs a version, such as 1.0.0."));
        }
        let needs_program = !self.tools.is_empty()
            || self.notifications.is_some()
            || self.code_host.is_some()
            || self.sandboxes.is_some();
        match &self.server {
            Some(server) => server.check()?,
            None if needs_program => return Err(invalid("What this plugin adds needs a [server] command.")),
            None if self.harnesses.is_empty() => return Err(invalid("This plugin adds nothing.")),
            None => {}
        }
        self.permissions.check()?;
        let is_fine = |(name, text): (&String, &String)| {
            self.permissions.secrets.contains(name) && text.chars().count() <= MAX_HELP
        };
        if !self.about_secrets.iter().all(is_fine) {
            let text =
                format!("[about_secrets] explains only its own secrets, in up to {MAX_HELP} characters.");
            return Err(invalid(text));
        }
        self.check_tools()?;
        self.check_harnesses()?;
        if self.notifications.as_ref().is_some_and(|entry| entry.fields.is_empty()) {
            return Err(invalid("[notifications] needs a field that says where to send them."));
        }
        if self.sandboxes.as_ref().is_some_and(|entry| entry.name.is_empty() || entry.longest_minutes == 0) {
            return Err(invalid("[sandboxes] needs a name and the most minutes that one can run."));
        }
        self.code_host.as_ref().map_or(Ok(()), CodeHostEntry::check)
    }

    fn check_tools(&self) -> Result<()> {
        let prefix = self.id.tool_prefix();
        let mut names = BTreeSet::new();
        for tool in &self.tools {
            tool.check()?;
            if !tool.name.starts_with(&prefix) || !names.insert(&tool.name) {
                let text =
                    format!("The name of the tool {} must be used once and start with {prefix}.", tool.name);
                return Err(invalid(text));
            }
        }
        let size: usize = self.tools.iter().map(|tool| tool.described().to_string().len()).sum();
        if self.tools.len() > MAX_TOOLS || size > MAX_TOOL_TEXT {
            let text = format!(
                "A plugin can add {MAX_TOOLS} tools with {MAX_TOOL_TEXT} characters, because every conversation \
                 pays for them. This one has {} with {size}.",
                self.tools.len()
            );
            return Err(invalid(text));
        }
        Ok(())
    }

    fn check_harnesses(&self) -> Result<()> {
        let prefix = self.id.harness_prefix();
        let mut names = BTreeSet::new();
        for harness in &self.harnesses {
            let text = |key: &str| harness.get(key).and_then(Value::as_str).unwrap_or_default();
            let name = text("name");
            let is_own =
                name.strip_prefix(&prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
            if !is_own || !names.insert(name) {
                let text =
                    format!("The name of the agent \"{name}\" must be used once and start with {prefix}.");
                return Err(invalid(text));
            }
            if text("title").is_empty() || text("program").is_empty() {
                return Err(invalid(format!("{name} needs a title and a program.")));
            }
            if let Some(field) = harness.keys().find(|key| !HARNESS_FIELDS.contains(&key.as_str())) {
                return Err(invalid(format!("{name}: a plugin can't set \"{field}\".")));
            }
        }
        Ok(())
    }

    /// Whether it can reach or run more than what the user approved.
    pub(crate) fn asks_for_more_than(&self, approved: &Self) -> bool {
        let (new, old) = (&self.permissions, &approved.permissions);
        let is_within = |host: &Host| old.network.iter().any(|known| host.is_within(known));
        !new.network.iter().all(is_within)
            || has_more(&new.read, &old.read)
            || has_more(&new.change, &old.change)
            || has_more(&new.secrets, &old.secrets)
            || has_more(&self.harnesses, &approved.harnesses)
            || (self.server.is_some() && approved.server.is_none())
            || (self.code_host.is_some() && self.code_host != approved.code_host)
            || self.sandboxes.as_ref().is_some_and(|new| {
                // Fewer abilities also matter, because the user chose limits by them.
                approved
                    .sandboxes
                    .as_ref()
                    .is_none_or(|old| old.name != new.name || has_more(&old.can, &new.can))
            })
    }

    /// As it is with the user's own code host. Without one, or if the plugin doesn't let the user choose, as it was.
    pub(crate) fn at(mut self, address: Option<&HostAddress>) -> Self {
        if let (Some(address), Some(entry)) = (address, &mut self.code_host)
            && entry.self_hosted
        {
            entry.address = address.clone();
        }
        self
    }

    /// Where the user gets a secret.
    pub(crate) fn help(&self) -> BTreeMap<String, String> {
        let address = self.code_host.as_ref().map(|entry| entry.address.to_string()).unwrap_or_default();
        let filled = |(name, text): (&String, &String)| (name.clone(), text.replace("{address}", &address));
        self.about_secrets.iter().map(filled).collect()
    }

    /// About what its tools add to every conversation that has them.
    pub(crate) fn about_tokens(&self) -> usize {
        self.tools.iter().map(|tool| tool.described().to_string().len()).sum::<usize>().div_ceil(TOKEN)
    }
}

fn has_more<T: PartialEq>(new: &[T], old: &[T]) -> bool {
    new.iter().any(|item| !old.contains(item))
}

impl Server {
    fn check(&self) -> Result<()> {
        let program = self.command.first().filter(|program| !program.is_empty());
        let program = program.ok_or_else(|| invalid("The [server] needs a command."))?;
        let is_inside =
            program.strip_prefix("./").is_some_and(|rest| !rest.split('/').any(|part| part == ".."));
        if program.contains('/') && !is_inside {
            return Err(invalid("The program must be in the plugin's folder, such as ./start, or in PATH."));
        }
        Ok(())
    }
}

impl Permissions {
    fn check(&self) -> Result<()> {
        for name in &self.secrets {
            let is_known = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
            let starts = |start: &&str| name.starts_with(start);
            // These change how programs start, also the one that limits the plugin.
            let is_taken = ["LD_", "DYLD_", "HUX", "NODE_", "PYTHON"].iter().any(starts)
                || ["PATH", "HOME", "SHELL", "BASH_ENV", "ENV", "LANG", "TMPDIR"].contains(&name.as_str())
                || name.ends_with("_PROXY");
            if is_taken || !name.starts_with(|c: char| c.is_ascii_uppercase()) || !name.chars().all(is_known)
            {
                let text = format!("\"{name}\" can't be the name of a secret. Use one such as ACME_KEY.");
                return Err(invalid(text));
            }
        }
        let is_full = |folder: &String| folder.starts_with('/') || folder.starts_with("~/");
        if let Some(folder) = self.read.iter().chain(&self.change).find(|folder| !is_full(folder)) {
            return Err(invalid(format!("\"{folder}\" must be a full path, or start with ~/.")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = r#"
        id = "acme.my-notes"
        name = "Notes"
        version = "1.0.0"
        protocol = 1
        [server]
        command = ["./notes"]
        [permissions]
        network = ["*.example.com"]
        secrets = ["ACME_KEY"]
        [[tools]]
        name = "my_notes_add"
        description = "Adds a note."
    "#;

    fn code(text: &str) -> &'static str {
        Manifest::parse(text).err().map_or("fine", |error| error.code())
    }

    #[test]
    fn a_manifest_says_everything_before_the_plugin_runs() {
        let manifest = Manifest::parse(NOTES).unwrap();
        assert_eq!(manifest.tools[0].described()["inputSchema"], serde_json::json!({ "type": "object" }));
        assert!((20..40).contains(&manifest.about_tokens()), "{}", manifest.about_tokens());
        let saved = serde_json::to_string(&manifest).unwrap();
        assert_eq!(serde_json::from_str::<Manifest>(&saved).unwrap(), manifest);
    }

    #[test]
    fn what_could_mislead_or_escape_is_refused() {
        for (old, new) in [
            ("acme.my-notes", "acme"),
            ("acme.my-notes", "../../x.y"),
            ("acme.my-notes", "acme.other"),
            ("acme.my-notes", "ac-me.my-notes"),
            ("my_notes_add", "tasks_add"),
            ("./notes", "../notes"),
            ("./notes", "./a/../../notes"),
            ("./notes", "/bin/sh"),
            ("ACME_KEY", "LD_PRELOAD"),
            ("ACME_KEY", "PATH"),
            ("ACME_KEY", "HTTPS_PROXY"),
            ("[permissions]", "[permissions]\nread = [\"notes\"]"),
            ("[permissions]", "[permissions]\neverything = true"),
            ("[server]\n        command = [\"./notes\"]", ""),
            ("*.example.com", "https://example.com/"),
            ("[[tools]]", "[about_secrets]\nOTHER_KEY = \"Ask Acme.\"\n[[tools]]"),
        ] {
            assert!(NOTES.contains(old), "{old}");
            assert_eq!(code(&NOTES.replace(old, new)), "invalid_plugin", "{new}");
        }
        assert_eq!(code(&NOTES.replace("protocol = 1", "protocol = 2\nnews = 1")), "other_protocol");
        let twice =
            NOTES.replace("[[tools]]", "[[tools]]\nname = \"my_notes_add\"\ndescription = \"\"\n[[tools]]");
        assert_eq!(code(&twice), "invalid_plugin");
        assert_eq!(code(&NOTES.replace("Adds a note.", &"x".repeat(MAX_TOOL_TEXT))), "invalid_plugin");
    }

    #[test]
    fn an_agent_of_a_plugin_can_not_replace_another() {
        let only = |name: &str, more: &str| {
            format!(
                "id = \"acme.a\"\nname = \"A\"\nversion = \"1\"\nprotocol = 1\n[[harnesses]]\nname = \"{name}\"\n\
                 title = \"A\"\nprogram = \"a\"\n{more}"
            )
        };
        assert_eq!(code(&only("acme-a", "")), "fine");
        assert_eq!(code(&only("acme-a-fast", "arguments = [\"--acp\"]")), "fine");
        for name in ["codex", "acme-ab", ""] {
            assert_eq!(code(&only(name, "")), "invalid_plugin", "{name}");
        }
        assert_eq!(code(&only("acme-a", "shared_login = {}")), "invalid_plugin");
    }

    #[test]
    fn only_more_access_needs_the_user_again() {
        let old = Manifest::parse(NOTES).unwrap();
        let asks = |from: &str, to: &str| {
            assert!(NOTES.contains(from), "{from}");
            Manifest::parse(&NOTES.replace(from, to)).unwrap().asks_for_more_than(&old)
        };
        assert!(!asks("1.0.0", "2.0.0"));
        assert!(!asks("*.example.com", "a.example.com"));
        assert!(!asks("secrets = [\"ACME_KEY\"]", ""));
        for (from, to) in [
            ("*.example.com", "example.com"),
            ("*.example.com", "*.example.com:22"),
            ("[\"ACME_KEY\"]", "[\"ACME_KEY\", \"OTHER_KEY\"]"),
            ("[permissions]", "[permissions]\nread = [\"~/a\"]"),
            ("[permissions]", "[permissions]\nchange = [\"~/a\"]"),
            ("[[tools]]", "[[harnesses]]\nname=\"acme-my-notes\"\ntitle=\"A\"\nprogram=\"a\"\n[[tools]]"),
            ("[[tools]]", "[sandboxes]\nname=\"A\"\ncan=[]\nlongest_minutes=5\n[[tools]]"),
            (
                "[[tools]]",
                "[code_host]\naddress=\"https://a.b\"\nname=\"A\"\npull=\"p\"\npull_path=\"/{repository}/{number}\"\n[[tools]]",
            ),
        ] {
            assert!(asks(from, to), "{to}");
        }
    }
}
