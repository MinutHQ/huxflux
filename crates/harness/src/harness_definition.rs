use std::{
    collections::BTreeMap,
    env::join_paths,
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use huxflux_protocol::Host;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    harness_accounts::Accounts, harness_apart::Apart, harness_keychain::Keychain, harness_usage::AnswerTokens,
};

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
    /// The agent itself, if `program` only translates for it. We never install it.
    #[serde(default)]
    pub uses: Option<Uses>,
    /// The official way to install the agent. Only the user runs it.
    #[serde(default)]
    pub install: Option<String>,
    /// The agent's own command for signing in. Huxflux never sees the credentials.
    #[serde(default)]
    pub sign_in: Option<String>,
    #[serde(default)]
    pub tools: ToolsAs,
    #[serde(default)]
    pub questions: Questions,
    /// What it has to reach when it runs with limits. Without this, it only runs without them.
    #[serde(default)]
    pub needs: Option<Needs>,
    /// How sandboxes can share its login. Without this, the user signs in to each. Never set it for a harness that
    /// runs commands from its login file, or whose settings can't stay apart.
    #[serde(default)]
    pub shared_login: Option<SharedLogin>,
    /// How it can have several logins. Without this, it has one.
    #[serde(default)]
    pub accounts: Option<Accounts>,
    /// Its login in the Keychain of a Mac, for agents with limits.
    #[serde(default)]
    pub keychain: Option<Keychain>,
    /// How to read tokens from its answer, if it doesn't report each call to a model.
    #[serde(default)]
    pub answer_tokens: Option<AnswerTokens>,
    /// The folder with skills, in a repository and in the user's home. Only for one that lists them like its commands.
    #[serde(default)]
    pub skills: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedLogin {
    pub at: LoginAt,
    /// Makes it keep the login there.
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    /// Folders next to its login that it would read for something else. They stay empty in every sandbox.
    #[serde(default)]
    pub closed: Vec<String>,
}

/// Huxflux only says where the login is, and never reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginAt {
    /// An environment variable that moves the login to another folder, and nothing else.
    Variable(String),
    /// Its login file, by its path in the user's home. Only if it still saves to the same file through a link.
    Link(String),
}

/// Everything else on the machine is hidden from an agent with limits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    /// Its own folders, by their path in the user's home. Its login is in there, which Huxflux never reads.
    #[serde(default)]
    pub folders: BTreeMap<String, OwnFolder>,
    /// Of its own service, for its model and its login.
    #[serde(default)]
    pub hosts: Vec<Host>,
    /// Without this, its agents with limits on a Mac can open each other's conversations, and the user is told.
    #[serde(default)]
    pub apart: Option<Apart>,
    /// A way to sign in that its agents with limits on a Mac can't use, such as "an API key that it saved". The user
    /// is told.
    #[serde(default)]
    pub closed_login: Option<String>,
    /// Variables for its folder for temporary files, if it doesn't use `TMPDIR`. `/tmp` is closed on a Mac.
    #[serde(default)]
    pub temporary: Vec<String>,
}

/// Names in one of its folders. One that ends with `/` is a folder. What isn't listed can only be read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnFolder {
    /// It may change these, such as its login. A `*` at the end stands for any text.
    #[serde(default)]
    pub changes: Vec<String>,
    /// Every workspace has its own, so an agent can't read the conversations of others.
    #[serde(default)]
    pub private: Vec<String>,
    /// Settings that could make it run something later, without limits. Closed even if they don't exist yet.
    #[serde(default)]
    pub protect: Vec<String>,
}

/// How to ask one short question for few tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Questions {
    /// Words in the names of its small models. The first model with one of them is used, in this order.
    #[serde(default)]
    pub small_models: Vec<String>,
    /// The `_meta` for such a session, such as to leave out the harness's own instructions and tools.
    #[serde(default)]
    pub session: Map<String, Value>,
}

/// How the agent gets the hub's tools. Never in both ways at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolsAs {
    /// Over MCP. An agent that can't use that gets commands.
    #[default]
    Mcp,
    /// As the `hux` command in its shell.
    Commands,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uses {
    pub program: String,
    /// The environment variable that tells the translator where the agent is.
    pub variable: String,
}

impl Harness {
    /// Ready to start with what is installed in these folders. `None` if the agent isn't there.
    pub async fn installed(&self, folders: &[PathBuf]) -> Result<Option<Self>> {
        let mut ready = self.clone();
        let agent = self.uses.as_ref().map_or(&self.program, |uses| &uses.program);
        let Some(agent) = find(agent, folders).await else { return Ok(None) };
        match &self.uses {
            Some(uses) => {
                ready.environment.insert(uses.variable.clone(), agent);
                if let Some(program) = find(&self.program, folders).await {
                    ready.program = program;
                }
            }
            None => ready.program = agent,
        }
        // Many of these are scripts that look for their interpreter there.
        let path = join_paths(folders)?.to_string_lossy().into_owned();
        ready.environment.entry("PATH".into()).or_insert(path);
        Ok(Some(ready))
    }
}

async fn find(program: &str, folders: &[PathBuf]) -> Option<String> {
    for folder in folders {
        // Joining a full path gives that path.
        let path = folder.join(program);
        if can_run(&path).await {
            return path.to_str().map(ToOwned::to_owned);
        }
    }
    None
}

async fn can_run(path: &Path) -> bool {
    let Ok(data) = tokio::fs::metadata(path).await else { return false };
    #[cfg(unix)]
    let is_allowed = std::os::unix::fs::PermissionsExt::mode(&data.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let is_allowed = true;
    data.is_file() && is_allowed
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The harnesses on this machine. None by default.
#[derive(Clone, Debug, Default)]
pub struct Harnesses(BTreeMap<String, Harness>);

impl Harnesses {
    pub fn built_in() -> Result<Self> {
        let mut harnesses = Self::default();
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
            // They become paths outside of the sandbox.
            let shared = harness.shared_login.iter();
            if let Some(name) = shared.flat_map(|login| &login.closed).find(|name| !is_name(name)) {
                let text = format!("\"{name}\" in {} must be the name of a folder.", harness.name);
                return Err(Error::invalid("invalid_harness", text));
            }
            let needs = harness.needs.as_ref();
            if let Some(why) = needs.and_then(|needs| needs.apart.as_ref()?.problem(needs)) {
                return Err(Error::invalid("invalid_harness", format!("{}: {why}", harness.name)));
            }
            if let Some(why) = harness.accounts.as_ref().and_then(Accounts::problem) {
                return Err(Error::invalid("invalid_harness", format!("{}: {why}", harness.name)));
            }
            if let Some(why) = harness.keychain.as_ref().and_then(Keychain::problem) {
                return Err(Error::invalid("invalid_harness", format!("{}: {why}", harness.name)));
            }
            self.0.insert(harness.name.clone(), harness);
        }
        Ok(())
    }

    /// For an agent that is installed somewhere else than expected.
    pub fn set_program(&mut self, name: &str, program: &Path) -> Result<()> {
        let program = program.to_str().ok_or_else(|| {
            Error::invalid("invalid_harness", format!("The path of {name} isn't valid text."))
        })?;
        let harness = self.0.get_mut(name).ok_or_else(|| unknown(name))?;
        let agent = harness.uses.as_mut().map_or(&mut harness.program, |uses| &mut uses.program);
        program.clone_into(agent);
        Ok(())
    }

    pub fn named(&self, name: &str) -> Result<&Harness> {
        self.0.get(name).ok_or_else(|| unknown(name))
    }

    /// Those whose agent is installed in one of these folders, ready to start.
    pub async fn installed(&self, folders: &[PathBuf]) -> Result<Vec<Harness>> {
        let mut found = Vec::new();
        for harness in self.all() {
            found.extend(harness.installed(folders).await?);
        }
        Ok(found)
    }

    pub fn all(&self) -> impl Iterator<Item = &Harness> {
        self.0.values()
    }
}

fn unknown(name: &str) -> Error {
    Error::not_found("unknown_harness", format!("This machine has no agent called {name}."))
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
            // Otherwise the translator would download its own copy of the agent.
            assert_eq!(harness.environment["npm_config_omit"], "optional");
            assert!(harness.uses.is_some());
        }
        for (folder, own) in
            harnesses.all().filter_map(|harness| harness.needs.as_ref()).flat_map(|needs| &needs.folders)
        {
            // Otherwise a login would be lost, or settings would be open.
            assert!(!own.changes.is_empty() && !own.protect.is_empty(), "{folder}");
            assert!(own.protect.iter().all(|name| !own.changes.contains(name)), "{folder}");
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
            r#"[{"name": "a", "title": "", "program": "x", "needs": {"apart": {"environment": {}, "kept": ["../b"]}}}]"#,
        ] {
            assert_eq!(harnesses.add(bad).unwrap_err().code(), "invalid_harness", "{bad}");
        }
    }
}
