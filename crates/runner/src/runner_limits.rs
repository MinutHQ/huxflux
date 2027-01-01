//! Turns the limits of an agent into a restricted process on this machine.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use huxflux_harness::{Harness, Launch, OwnFolder, ToolServer};
use huxflux_hux::SOCKET;
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{AccessLevel, AccessWay, Host, Limits, RunsIn};
use huxflux_sandbox::{
    Instead, Locked, OnMac, Places, Protected, Ready, Restricted, Rules, ToolsAddress, chosen_folder,
};
use huxflux_vcs::Workspace;
use tokio::fs;
use url::Url;

use crate::{
    runner_adapters::{adapter, program_folder},
    runner_apart::{keep_apart, warning},
    runner_commands::Tools,
    runner_credentials::credentials,
    runner_setup::Setup,
    runner_systems::built_in,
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

/// A harness with limits. The process keeps its connections while this is kept.
pub(crate) struct Limited {
    pub(crate) launch: Launch,
    pub(crate) tools: Option<ToolServer>,
    pub(crate) keep: Ready,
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
        vec![
            AccessWay { runs_in, level: AccessLevel::Limited, problem: limited, warning: open },
            AccessWay { runs_in, level: AccessLevel::Full, problem: None, warning: None },
        ]
    }

    /// Whether nothing has to be added here. An error if this isn't the place that was chosen.
    fn needs_no_limits(&self, limits: &Limits) -> Result<bool> {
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
    async fn restrict(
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

    pub(crate) async fn limit_harness(
        &self,
        harness: &Harness,
        limits: &Limits,
        place: Spot<'_>,
        tools: Option<ToolServer>,
    ) -> Result<Option<Limited>> {
        if self.needs_no_limits(limits)? {
            return Ok(None);
        }
        let needs = harness.needs.as_ref().ok_or_else(|| {
            let text = format!(
                "Huxflux doesn't know what {} needs to run with limits. Add `needs` to it in the settings of this \
                 machine, or let it run without limits.",
                harness.title
            );
            Error::conflict("limits_unavailable", text)
        })?;
        let harness = adapter(&self.setup, harness).await?;
        let hosts = needs.hosts.clone();
        let mut extra = Extra { hosts, back: true, ..Extra::default() };
        let mut environment = harness.environment.clone();
        for program in
            [Some(&harness.program), harness.uses.as_ref().and_then(|uses| environment.get(&uses.variable))]
                .into_iter()
                .flatten()
        {
            extra.read.extend(program_folder(program, &self.setup.user_home).await);
        }
        // Not the link to it, because that can't be seen inside.
        if let Some(uses) = &harness.uses
            && let Some(agent) = environment.get_mut(&uses.variable)
            && let Ok(real) = fs::canonicalize(&agent).await
        {
            *agent = real.to_string_lossy().into_owned();
        }
        let program = fs::canonicalize(&harness.program).await;
        let program = program.map_or(harness.program, |real| real.to_string_lossy().into_owned());
        // Scripts look for their interpreter there.
        for name in ["node", "bun"] {
            if let Some(found) =
                self.setup.path.iter().map(|folder| folder.join(name)).find(|path| path.is_file())
            {
                extra.read.extend(program_folder(&found.to_string_lossy(), &self.setup.user_home).await);
                if let Some(folder) = fs::canonicalize(&found).await?.parent() {
                    let path = environment.entry("PATH".into()).or_default();
                    *path = format!("{path}:{}", folder.display());
                }
            }
        }
        let apart = needs.apart.as_ref().filter(|_| NEEDS_APART);
        for (folder, own) in &needs.folders {
            if apart.is_none_or(|apart| !apart.moved.contains(folder)) {
                self.own_folder(&mut extra, folder, own, &format!("{}/{}", place.name, harness.name)).await?;
            }
        }
        if let Some(apart) = apart {
            let own = self.setup.home.join("private").join(place.name).join(&harness.name);
            let kept = keep_apart(needs, apart, &self.setup.user_home, &own).await?;
            extra.change.extend(kept.change);
            extra.protect.extend(kept.protect);
            extra.links.extend(kept.links);
            extra.on_mac = kept.on_mac;
            environment.extend(kept.environment);
        }
        if let Some(socket) = environment.get(SOCKET) {
            extra.sockets.push(socket.into());
            if let Some(hux) = &self.setup.hux {
                let at = self.setup.home.join("bin/hux");
                extra.instead.push(Instead { at, source: hux.program.clone(), change: false });
            }
        }
        extra.tools = tools.as_ref().map(|server| server.url.clone());
        let command = Command { program, arguments: harness.arguments, environment };
        let Some(ready) = self.restrict(limits, place, command, extra).await? else { return Ok(None) };
        let launch = Launch {
            program: ready.program.clone(),
            arguments: ready.arguments.clone(),
            environment: ready.environment.clone(),
        };
        let tools = tools.map(|server| {
            let url = ready.tools_url.clone().unwrap_or_default();
            ToolServer { url, ..server }
        });
        Ok(Some(Limited { launch, tools, keep: ready }))
    }

    /// One of the harness's folders in the user's home. Nobody here opens what is in it.
    async fn own_folder(&self, extra: &mut Extra, folder: &str, own: &OwnFolder, name: &str) -> Result<()> {
        let at = self.setup.user_home.join(folder);
        // Without it, the user has not signed in yet, and the harness says so.
        let Ok(real) = fs::canonicalize(&at).await else { return Ok(()) };
        extra.change.push(real.clone());
        if real != at {
            extra.links.push((at, real.clone()));
        }
        let mine = self.setup.home.join("private").join(name).join(folder);
        for entry in &own.private {
            let source = Protected::named(&mine, entry);
            source.make().await?;
            extra.instead.push(Instead { at: real.join(trimmed(entry)), source: source.path, change: true });
        }
        extra.protect.extend(own.protect.iter().map(|entry| Protected::named(&real, entry)));
        let mut entries = fs::read_dir(&real).await?;
        while let Some(entry) = entries.next_entry().await? {
            let found = entry.file_name().to_string_lossy().into_owned();
            let is_listed = own.changes.iter().chain(&own.private).any(|listed| fits(listed, &found));
            if !is_listed {
                extra.protect.push(Protected { path: entry.path(), content: Some(""), matters: false });
            }
        }
        Ok(())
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
struct Extra {
    read: Vec<PathBuf>,
    change: Vec<PathBuf>,
    protect: Vec<Protected>,
    instead: Vec<Instead>,
    links: Vec<(PathBuf, PathBuf)>,
    on_mac: OnMac,
    sockets: Vec<PathBuf>,
    hosts: Vec<Host>,
    tools: Option<String>,
    terminal: bool,
    back: bool,
}

/// Whether the sandbox here can't show a folder in place of another.
const NEEDS_APART: bool = cfg!(target_os = "macos");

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

fn trimmed(entry: &str) -> String {
    entry.trim_end_matches('/').to_owned()
}

fn fits(listed: &str, name: &str) -> bool {
    match listed.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => trimmed(listed) == name,
    }
}
