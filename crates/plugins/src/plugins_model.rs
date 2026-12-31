use std::collections::BTreeMap;

use huxflux_kernel::{ApiKey, Error, Result};
use huxflux_protocol::Ability;
use huxflux_tools::Audience;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    plugins_code_host::{CodeHostEntry, HostAddress},
    plugins_id::PluginId,
    plugins_manifest::Manifest,
};

/// As saved.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    pub(crate) id: PluginId,
    pub(crate) current: Option<PluginCopy>,
    pub(crate) waiting: Option<PluginCopy>,
    pub(crate) is_on: bool,
    pub(crate) revision: u64,
    pub(crate) is_running: bool,
    pub(crate) audience: Audience,
    pub(crate) problem: Option<String>,
    /// The user's own code host.
    pub(crate) address: Option<HostAddress>,
}

/// One version of a plugin, copied into the hub's own folder. Later changes to the original don't reach it.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginCopy {
    /// The folder or archive that the user named.
    pub origin: String,
    /// The name of its folder.
    pub copy: String,
    pub manifest: Manifest,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddPlugin {
    /// A folder or a `.tar.gz` file on the hub's computer, as a full path.
    pub from: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// The `copy` that the user was shown.
    pub copy: String,
    /// Which agents get its tools. Every agent if missing, or as before for an update.
    #[serde(default)]
    pub audience: Option<Audience>,
}

/// What is left out stays as it is.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginChange {
    /// `true` also starts one again that is on.
    pub on: Option<bool>,
    pub audience: Option<Audience>,
    /// Where the user's own code host is, such as `https://code.example.com`, if the plugin lets them choose. Keys for
    /// the one before are deleted.
    #[schema(value_type = Option<String>)]
    pub address: Option<HostAddress>,
    /// By name. `null` deletes one.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, String>)]
    pub secrets: BTreeMap<String, Option<ApiKey>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Plugin {
    #[schema(value_type = String)]
    pub id: PluginId,
    /// What the user approved. Missing until then.
    pub current: Option<PluginAbout>,
    /// Waits for approval, because it is new or asks for more than before. It doesn't run.
    pub waiting: Option<PluginAbout>,
    pub is_on: bool,
    pub is_running: bool,
    pub audience: Audience,
    /// It starts once it has these.
    pub missing_secrets: Vec<String>,
    /// Why it isn't running.
    pub problem: Option<String>,
}

/// Show all of this before the user approves it.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct PluginAbout {
    pub copy: String,
    /// The folder or archive it came from.
    pub from: String,
    pub name: String,
    pub description: String,
    pub version: String,
    /// The program that runs on the hub's computer. It reaches only what is listed here.
    pub command: Vec<String>,
    /// Places on the network.
    pub network: Vec<String>,
    /// Folders it can read.
    pub read: Vec<String>,
    /// Folders it can change.
    pub change: Vec<String>,
    /// Keys that it asks the user for.
    pub secrets: Vec<String>,
    /// How the user gets them, by name. Show it as plain text.
    pub about_secrets: BTreeMap<String, String>,
    pub tools: Vec<PluginTool>,
    /// About what its tools add to every conversation that has them.
    pub about_tokens: usize,
    /// Fields of a device's address, if it can send notifications. Its `way` is the plugin's ID.
    pub notifications: Option<Vec<String>>,
    /// Coding agents. These run where agents run and with the same limits as others, not with those of the plugin.
    pub harnesses: Vec<Value>,
    pub code_host: Option<PluginCodeHost>,
    pub sandboxes: Option<PluginSandboxes>,
}

/// A cloud service at which it makes sandboxes. Say that the user pays for them there, and that the plugin and the
/// service get the credentials of a profile, to add them outside of the sandbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct PluginSandboxes {
    pub name: String,
    pub can: Vec<Ability>,
    pub longest_minutes: u32,
}

/// The code host that a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct PluginCodeHost {
    pub name: String,
    /// It gets the plugin's keys.
    pub address: String,
    /// The user can say where their own one is.
    pub self_hosted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct PluginTool {
    pub name: String,
    pub description: String,
}

impl PluginAbout {
    fn new(PluginCopy { origin, copy, manifest }: PluginCopy) -> Self {
        let (about_tokens, about_secrets) = (manifest.about_tokens(), manifest.help());
        let own = manifest.code_host.as_ref().map(|entry| entry.address.host().clone());
        let mut network = manifest.permissions.network;
        network.extend(own.filter(|own| !network.contains(own)));
        let code_host = |entry: CodeHostEntry| PluginCodeHost {
            name: entry.name,
            address: entry.address.to_string(),
            self_hosted: entry.self_hosted,
        };
        let tool =
            |tool: huxflux_tools::AddedTool| PluginTool { name: tool.name, description: tool.description };
        Self {
            copy,
            from: origin,
            name: manifest.name,
            description: manifest.description,
            version: manifest.version,
            command: manifest.server.map(|server| server.command).unwrap_or_default(),
            network: network.into_iter().map(String::from).collect(),
            read: manifest.permissions.read,
            change: manifest.permissions.change,
            secrets: manifest.permissions.secrets,
            about_secrets,
            tools: manifest.tools.into_iter().map(tool).collect(),
            about_tokens,
            notifications: manifest.notifications.map(|entry| entry.fields),
            harnesses: manifest.harnesses.into_iter().map(Value::Object).collect(),
            code_host: manifest.code_host.map(code_host),
            sandboxes: manifest.sandboxes.map(|entry| PluginSandboxes {
                name: entry.name,
                can: entry.can,
                longest_minutes: entry.longest_minutes,
            }),
        }
    }
}

impl Record {
    pub(crate) fn new(id: PluginId) -> Self {
        Self {
            id,
            current: None,
            waiting: None,
            is_on: false,
            revision: 0,
            is_running: false,
            audience: Audience::default(),
            problem: None,
            address: None,
        }
    }

    /// With the user's own code host.
    fn placed(&self, copy: PluginCopy) -> PluginCopy {
        PluginCopy { manifest: copy.manifest.at(self.address.as_ref()), ..copy }
    }

    /// What the user approved.
    pub(crate) fn approved(&self) -> Option<PluginCopy> {
        self.current.clone().map(|copy| self.placed(copy))
    }

    /// Where its keys go.
    pub(crate) fn host(&self) -> Option<HostAddress> {
        self.approved()?.manifest.code_host.map(|entry| entry.address)
    }

    /// True if keys for the code host before must be forgotten.
    pub(crate) fn move_to(&mut self, address: HostAddress) -> Result<bool> {
        let entry = |copy: &PluginCopy| copy.manifest.code_host.clone().filter(|entry| entry.self_hosted);
        let entries: Vec<_> =
            [&self.current, &self.waiting].into_iter().flatten().filter_map(entry).collect();
        if entries.is_empty() {
            let text = "This plugin works only with the code host it was made for.";
            return Err(Error::invalid("fixed_address", text));
        }
        let before = self.address.take();
        let is_other = entries.iter().any(|entry| *before.as_ref().unwrap_or(&entry.address) != address);
        self.address = Some(address);
        Ok(is_other)
    }

    /// `secrets` are the names of those that the user gave.
    pub(crate) fn shown(self, secrets: &[String]) -> Plugin {
        Plugin {
            missing_secrets: self.missing(secrets),
            id: self.id.clone(),
            current: self.approved().map(PluginAbout::new),
            waiting: self.waiting.clone().map(|copy| PluginAbout::new(self.placed(copy))),
            is_on: self.is_on,
            is_running: self.is_running,
            audience: self.audience,
            problem: self.problem,
        }
    }

    pub(crate) fn missing(&self, secrets: &[String]) -> Vec<String> {
        let wanted = self.current.iter().flat_map(|current| &current.manifest.permissions.secrets);
        wanted.filter(|name| !secrets.contains(name)).cloned().collect()
    }

    /// A new version waits if it asks for more than what the user approved. So does one from another place, because
    /// anyone can use this ID, and it would get the keys and the data.
    pub(crate) fn receive(&mut self, copy: PluginCopy) {
        let is_known = |approved: &PluginCopy| {
            copy.origin == approved.origin && !copy.manifest.asks_for_more_than(&approved.manifest)
        };
        if self.current.as_ref().is_some_and(is_known) {
            self.accept(copy);
        } else {
            self.waiting = Some(copy);
        }
    }

    /// `copy` is what the user was shown, which can have changed since.
    pub(crate) fn approve(&mut self, copy: &str) -> Result<()> {
        let Some(waiting) = self.waiting.take_if(|waiting| waiting.copy == copy) else {
            let text = "This isn't what waits for approval any more. Look at it again.";
            return Err(Error::conflict("plugin_changed", text));
        };
        self.accept(waiting);
        self.is_on = true;
        Ok(())
    }

    fn accept(&mut self, copy: PluginCopy) {
        self.current = Some(copy);
        self.waiting = None;
        self.start_again();
    }

    /// What runs now is about to end, and nothing it still reports counts.
    pub(crate) fn start_again(&mut self) {
        self.revision += 1;
        self.is_running = false;
        self.problem = None;
    }

    /// Whether this is new. News about an earlier revision says nothing about the one that runs now.
    pub(crate) fn hear(&mut self, revision: u64, run: Run) -> bool {
        if revision != self.revision {
            return false;
        }
        let before = (self.is_running, self.problem.clone());
        self.is_running = run == Run::Started;
        self.is_on &= !matches!(run, Run::GivenUp(_));
        if let Run::Failed(problem) | Run::GivenUp(problem) = run {
            self.problem = Some(problem);
        }
        before != (self.is_running, self.problem.clone()) || !self.is_on
    }
}

/// How the program of a plugin is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    Started,
    /// It is started again after a while.
    Failed(String),
    /// It failed too often. Only the user turns it on again.
    GivenUp(String),
}

pub(crate) fn not_found() -> Error {
    Error::not_found("plugin_not_found", "There is no such plugin.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(name: &str, hosts: &str) -> PluginCopy {
        let text = format!(
            "id = \"acme.a\"\nname = \"A\"\nversion = \"1\"\nprotocol = 1\nserver.command = [\"./a\"]\n\
             permissions.network = [{hosts}]\n[[tools]]\nname = \"a_x\"\ndescription = \"\""
        );
        PluginCopy { origin: "/a".into(), copy: name.into(), manifest: Manifest::parse(&text).unwrap() }
    }

    /// What runs, and what waits.
    fn names(record: &Record) -> (Option<&str>, Option<&str>) {
        let [current, waiting] =
            [&record.current, &record.waiting].map(|copy| copy.as_ref().map(|copy| copy.copy.as_str()));
        (current, waiting)
    }

    #[test]
    fn nothing_new_runs_before_the_user_has_seen_what_it_reaches() {
        let mut record = Record::new("acme.a".parse().unwrap());
        record.receive(copy("first", ""));
        assert_eq!((names(&record), record.is_on), ((None, Some("first")), false));
        assert_eq!(record.approve("other").unwrap_err().code(), "plugin_changed");
        assert_eq!(names(&record), (None, Some("first")), "still waits");
        record.approve("first").unwrap();
        assert_eq!((names(&record), record.is_on, record.revision), ((Some("first"), None), true, 1));

        record.receive(copy("same", ""));
        assert_eq!((names(&record), record.revision), ((Some("same"), None), 2));
        record.receive(copy("more", "\"example.com\""));
        assert_eq!(
            (names(&record), record.revision),
            ((Some("same"), Some("more")), 2),
            "the old one goes on"
        );
        assert_eq!(record.approve("same").unwrap_err().code(), "plugin_changed");
    }

    #[test]
    fn what_an_earlier_program_reports_changes_nothing() {
        let mut record = Record::new("acme.a".parse().unwrap());
        record.receive(copy("first", ""));
        record.approve("first").unwrap();
        assert!(record.hear(1, Run::Started));
        assert!(!record.hear(1, Run::Started), "that is known");
        record.receive(copy("second", ""));
        for late in [Run::Started, Run::Failed("late".into()), Run::GivenUp("late".into())] {
            assert!(!record.hear(1, late));
            assert_eq!((record.is_on, record.is_running, &record.problem), (true, false, &None));
        }
        assert!(record.hear(2, Run::GivenUp("It ended.".into())));
        assert!(!record.is_on);
    }

    #[test]
    fn an_update_does_not_turn_a_plugin_on() {
        let mut record = Record::new("acme.a".parse().unwrap());
        record.receive(copy("first", ""));
        record.approve("first").unwrap();
        record.is_on = false;
        record.receive(copy("second", ""));
        assert_eq!((names(&record), record.is_on), ((Some("second"), None), false));
    }

    #[test]
    fn another_plugin_with_the_same_id_does_not_get_its_place() {
        let mut record = Record::new("acme.a".parse().unwrap());
        record.receive(copy("first", ""));
        record.approve("first").unwrap();
        for _ in 0..2 {
            record.receive(PluginCopy { origin: "/tmp/other".into(), ..copy("fake", "") });
            assert_eq!(names(&record), (Some("first"), Some("fake")));
            record.waiting = None;
        }
    }
}
