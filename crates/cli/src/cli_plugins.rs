//! Runs plugins as restricted processes, and checks one for its author.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use anyhow::{Context, bail};
use huxflux_kernel::{Error, Result};
use huxflux_plugins::{Limited, Limits, Start, check_plugin};
use huxflux_protocol::Network;
use huxflux_runner::program_folder;
use huxflux_sandbox::{Places, Restricted, Rules, Tool, chosen_folder};
use tokio::fs;

use crate::cli_settings::Settings;

/// Where programs of the system are. Inside, a plugin finds only its own program besides these.
const SYSTEM: &str = "/usr/local/bin:/usr/bin:/bin";

pub(crate) struct PluginLimits {
    /// Missing if this computer can't restrict anything.
    pub(crate) tool: Option<Tool>,
    pub(crate) path: Vec<PathBuf>,
    pub(crate) user_home: PathBuf,
    /// Huxflux's own folder, which no plugin may see.
    pub(crate) private: PathBuf,
    /// For what is made for one run.
    pub(crate) scratch: PathBuf,
    /// The hub's own address, which no plugin may reach.
    pub(crate) hub: (String, u16),
    /// What runs in every sandbox.
    pub(crate) programs: Vec<PathBuf>,
}

#[async_trait::async_trait]
impl Limits for PluginLimits {
    async fn limit(&self, start: Start) -> Result<Limited> {
        let refused =
            |why: &str| Error::conflict("limits_unavailable", format!("It runs only with limits. {why}"));
        let tool = self.tool.as_ref().ok_or_else(|| refused("This computer has no way to limit it."))?;
        tool.check().await.map_err(|why| refused(&why))?;
        let Start {
            folder,
            data,
            command,
            permissions,
            code_host,
            named,
            makes_sandboxes,
            mut environment,
            ..
        } = start;
        let mut network = permissions.network;
        network.extend(code_host.map(|address| address.host().clone()));
        let names = ["localhost", "127.0.0.1", "::1"];
        let uses_this_computer = network.iter().any(|host| names.contains(&host.name()));
        let (folder, data) = (fs::canonicalize(folder).await?, fs::canonicalize(data).await?);
        let mut places = Places { read: vec![folder.clone()], change: vec![data], ..Places::default() };
        for (texts, change) in [(&permissions.read, false), (&permissions.change, true)] {
            for text in texts {
                let private = [self.private.clone()];
                let chosen = chosen_folder(text, &self.user_home, &private, change).await?;
                if change { &mut places.change } else { &mut places.read }.push(chosen);
            }
        }
        if makes_sandboxes {
            places.read.extend(self.programs.iter().filter(|program| program.is_file()).cloned());
        }
        let mut command = command.into_iter();
        let name = command.next().unwrap_or_default();
        let program = if let Some(own) = name.strip_prefix("./") {
            folder.join(own)
        } else {
            let found = self.path.iter().map(|folder| folder.join(&name)).find(|path| path.is_file());
            let found = found.ok_or_else(|| {
                Error::conflict("program_missing", format!("It needs {name}, which isn't installed here."))
            })?;
            places.read.extend(program_folder(&found.to_string_lossy(), &self.user_home).await);
            fs::canonicalize(found).await?
        };
        let own = program.parent().filter(|_| !name.starts_with("./"));
        let path = own.map_or(SYSTEM.into(), |own| format!("{}:{SYSTEM}", own.display()));
        environment.insert("PATH".into(), path);
        let restricted = Restricted {
            home: self.user_home.clone(),
            scratch: self.scratch.clone(),
            folder,
            program: program.to_string_lossy().into_owned(),
            arguments: command.collect(),
            environment,
            places,
            sockets: Vec::new(),
            rules: Rules {
                network: Network::Hosts(network),
                named: named.into_iter().collect(),
                hub: Some(self.hub.clone()),
                ..Rules::default()
            },
            tools: None,
            back: false,
            makes_sandboxes: false,
            terminal: false,
        };
        let ready = tool.prepare(restricted).await?;
        let (program, arguments) = (ready.program.clone().into(), ready.arguments.clone());
        let mut environment: BTreeMap<_, _> = ready.environment.clone();
        if uses_this_computer {
            // Inside, `localhost` is another place, so requests to this one have to go through the proxy too.
            environment.retain(|name, _| !name.eq_ignore_ascii_case("no_proxy"));
        }
        Ok(Limited { program, arguments, environment, keep: Box::new(ready) })
    }
}

/// Fails if anything is wrong with the plugin.
#[expect(clippy::print_stdout, reason = "for the author")]
pub(crate) async fn check(settings: &Settings, from: PathBuf) -> anyhow::Result<()> {
    let from = std::path::absolute(from)?.to_str().context("the path isn't plain text")?.to_owned();
    fs::create_dir_all(&settings.home).await?;
    let place =
        tempfile::Builder::new().prefix("check").tempdir_in(fs::canonicalize(&settings.home).await?)?;
    let checks = check_plugin(from, place.path(), Arc::new(settings.plugin_limits()?)).await;
    let checks = checks.map_err(|error| anyhow::anyhow!("{error}"))?;
    let mut wrong = 0;
    for check in &checks {
        match &check.problem {
            None => println!("ok     {}", check.name),
            Some(problem) => {
                wrong += 1;
                println!("wrong  {}\n       {problem}", check.name);
            }
        }
    }
    if wrong > 0 {
        bail!("{wrong} of {} checks failed", checks.len());
    }
    Ok(())
}
