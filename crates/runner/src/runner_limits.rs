//! Turns the limits of an agent into a restricted process on this machine.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use huxflux_protocol::{AccessLevel, AccessWay, Host, Limits, RunsIn};
use huxflux_sandbox::{
    Instead, Locked, OnMac, Places, Protected, Ready, Restricted, Rules, ToolsAddress, chosen_folder,
};
use huxflux_vcs::Workspace;
use tokio::fs;
use url::Url;

use crate::{
    runner_apart::warning, runner_commands::Tools, runner_credentials::credentials,
    runner_pages::browser_warning, runner_setup::Setup, runner_systems::built_in,
    runner_terminals::SURROUNDINGS,
};

/// What gets limited, and where it works.
pub(crate) struct Spot<'a> {
    /// Names what belongs to this place only. Its workspace, or what else it is for.
    pub(crate) name: &'a str,
    pub(crate) folder: &'a Path,
    /// For what version control keeps about it. Missing if it isn't a workspace.
    pub(crate) notes: Option<PathBuf>,
    pub(crate) more_folders: Vec<PathBuf>,
}

pub(crate) struct Command {
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
    pub(crate) environment: BTreeMap<String, String>,
}

impl Tools {
    /// What agents here can be given. Someone outside holds the limits of a sandbox, so both levels work there.
    pub(crate) async fn access(&self) -> Vec<AccessWay> {
        let runs_in = self.setup.sandbox.unwrap_or_default();
        let limited = match &self.setup.restricted {
            _ if self.setup.sandbox.is_some() => None,
            Some(tool) => tool.check().await.err(),
            None => Some("This machine has no way to restrict programs that Huxflux knows.".to_owned()),
        };
        let open = if NEEDS_APART && limited.is_none() && self.setup.sandbox.is_none() {
            warning(self.harnesses.all().installed(&self.setup.path).await.unwrap_or_default().iter())
        } else {
            None
        };
        let browser_warning = self.setup.sandbox.is_none().then(browser_warning).flatten();
        vec![
            AccessWay {
                runs_in,
                level: AccessLevel::Limited,
                problem: limited,
                warning: open,
                browser_warning,
            },
            AccessWay {
                runs_in,
                level: AccessLevel::Full,
                problem: None,
                warning: None,
                browser_warning: None,
            },
        ]
    }

    /// Whether nothing has to be added here. An error if this isn't the place that was chosen.
    pub(crate) fn needs_no_limits(&self, limits: &Limits) -> Result<bool> {
        // In a sandbox, full access to a machine is less than what was chosen.
        if limits.is_unlimited() {
            return Ok(true);
        }
        let here = self.setup.sandbox.unwrap_or_default();
        if limits.runs_in != here {
            return Err(Error::conflict("limits_unavailable", elsewhere(limits.runs_in)));
        }
        Ok(here != RunsIn::Machine)
    }

    /// `None` if it has no limits. Never something weaker than what was asked for.
    pub(crate) async fn restrict(
        &self,
        limits: &Limits,
        place: Spot<'_>,
        command: Command,
        extra: Extra,
    ) -> Result<Option<Ready>> {
        let refused = |why: &str| Error::conflict("limits_unavailable", why);
        if self.needs_no_limits(limits)? {
            return Ok(None);
        }
        let tool = self.setup.restricted.as_ref();
        let tool = tool.ok_or_else(|| refused("This machine can't restrict what an agent reaches."))?;
        tool.check().await.map_err(|why| refused(&format!("This agent runs only with limits. {why}")))?;

        let setup = &self.setup;
        let mut places = self.places(limits, &place).await?;
        let mut environment = command.environment;
        if let Some(notes) = place.notes {
            let workspace = Workspace { folder: place.folder.into(), notes };
            let access = built_in().detect(place.folder).await?.agent_access(&workspace).await?;
            places.read.extend(access.read);
            places.change.extend(access.change);
            places.protect.extend(access.protect.into_iter().map(|(path, content)| Protected {
                path,
                content,
                matters: true,
            }));
            places.locked.extend(access.locked.into_iter().map(|locked| Locked {
                file: locked.file,
                lock: locked.lock,
                draft: locked.draft,
            }));
            environment.extend(access.environment);
        }
        places.read.extend(extra.read);
        places.change.extend(extra.change);
        places.protect.extend(extra.protect);
        places.instead.extend(extra.instead);
        places.links = extra.links;
        places.temporary = extra.temporary;
        places.on_mac = extra.on_mac;
        let url = extra.tools.as_ref().and_then(|url| url.parse::<Url>().ok());
        let rules = Rules {
            network: limits.network.clone(),
            harness: extra.hosts,
            hub: url.as_ref().and_then(place_of).or_else(|| hub_of(setup)),
            credentials: credentials(setup, &limits.credentials).await?,
            named: Vec::new(),
            localhost: None,
        };
        let tools = match (&extra.tools, url) {
            (Some(_), Some(url)) => Some(ToolsAddress { url, http: setup.http() }),
            _ => None,
        };
        let restricted = Restricted {
            home: setup.user_home.clone(),
            scratch: setup.home.join("restricted"),
            folder: place.folder.into(),
            program: command.program,
            arguments: command.arguments,
            environment,
            places,
            sockets: extra.sockets,
            rules,
            tools,
            terminal: extra.terminal,
            back: extra.back,
            makes_sandboxes: false,
        };
        tool.prepare(restricted).await.map(Some)
    }

    async fn places(&self, limits: &Limits, place: &Spot<'_>) -> Result<Places> {
        let Self { setup, .. } = self;
        if !fs::try_exists(place.folder).await? {
            return Err(Error::not_found("workspace_missing", "The workspace's folder is gone."));
        }
        let mut places = Places::default();
        let chosen = |text: String, change| async move {
            chosen_folder(&text, &setup.user_home, &setup.private, change).await
        };
        if !place.folder.starts_with(&setup.home) {
            chosen(place.folder.to_string_lossy().into_owned(), true).await?;
        }
        places.change.push(place.folder.into());
        places.change.extend(place.more_folders.iter().cloned());
        for text in &limits.read {
            places.read.push(chosen(text.clone(), false).await?);
        }
        for text in &limits.change {
            places.change.push(chosen(text.clone(), true).await?);
        }
        Ok(places)
    }

    /// A command that checks the work of an agent, with the same limits.
    pub(crate) async fn limit_command(
        &self,
        limits: &Limits,
        place: Spot<'_>,
        script: &str,
    ) -> Result<Option<Ready>> {
        self.restrict(limits, place, self.script(script)?, Extra::default()).await
    }

    /// The same for a program that gets a terminal of its own. By default, that is a shell.
    pub(crate) async fn limit_terminal(
        &self,
        limits: &Limits,
        place: Spot<'_>,
        script: Option<&str>,
    ) -> Result<Option<Ready>> {
        let mut command = self.script(script.unwrap_or(ANY_SHELL))?;
        command.environment.extend(SURROUNDINGS.map(|(name, value)| (name.into(), value.into())));
        self.restrict(limits, place, command, Extra { terminal: true, back: true, ..Extra::default() }).await
    }

    fn script(&self, script: &str) -> Result<Command> {
        let path = std::env::join_paths(&self.setup.path)?.to_string_lossy().into_owned();
        let environment = BTreeMap::from([("PATH".to_owned(), path)]);
        Ok(Command { program: "/bin/sh".into(), arguments: vec!["-c".into(), script.into()], environment })
    }
}

/// What a harness needs on top of what the user allows.
#[derive(Default)]
pub(crate) struct Extra {
    pub(crate) read: Vec<PathBuf>,
    pub(crate) change: Vec<PathBuf>,
    pub(crate) protect: Vec<Protected>,
    pub(crate) instead: Vec<Instead>,
    pub(crate) links: Vec<(PathBuf, PathBuf)>,
    pub(crate) temporary: Vec<String>,
    pub(crate) on_mac: OnMac,
    pub(crate) sockets: Vec<PathBuf>,
    pub(crate) hosts: Vec<Host>,
    pub(crate) tools: Option<String>,
    pub(crate) terminal: bool,
    pub(crate) back: bool,
}

/// Whether the sandbox here can't show a folder in place of another.
pub(crate) const NEEDS_APART: bool = cfg!(target_os = "macos");

/// Why a program with limits had to end.
pub(crate) fn replaced(path: &Path) -> Error {
    let text = format!(
        "{} changed while an agent with limits was running, so the agent was stopped to keep it closed. Send a \
         message to go on.",
        path.display()
    );
    Error::conflict("limits_changed", text)
}

/// The user's own can be somewhere that is closed, and so are its settings.
const ANY_SHELL: &str = "command -v bash >/dev/null && exec bash; exec sh";

fn elsewhere(wanted: RunsIn) -> &'static str {
    match wanted {
        RunsIn::LocalSandbox => {
            "This machine isn't a sandbox on your computer. Make one, and let the agent work there."
        }
        RunsIn::CloudSandbox => {
            "This machine isn't a sandbox at a cloud service. Make one, and let the agent work there."
        }
        RunsIn::Machine => {
            "This machine is a sandbox, which has limits of its own. Choose the sandbox as the place where the agent \
             runs."
        }
    }
}

/// Its address, which nothing with limits may reach.
pub(crate) fn hub_of(setup: &Setup) -> Option<(String, u16)> {
    place_of(&setup.tools_url.as_ref()?.parse().ok()?)
}

fn place_of(url: &Url) -> Option<(String, u16)> {
    Some((url.host_str()?.to_owned(), url.port_or_known_default()?))
}
