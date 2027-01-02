use std::{
    collections::BTreeMap,
    env::{consts::EXE_SUFFIX, home_dir, split_paths, var_os},
    io::ErrorKind,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
};

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use huxflux_docker::Login;
use huxflux_harness::{Harness, Harnesses};
use huxflux_hub::{Limits, Supplies};
use huxflux_kernel::Token;
use huxflux_pages::{Driver, Programs};
use huxflux_protocol::{Host, RunsIn};
use huxflux_releases::{Key, Source, running_program, running_text};
use huxflux_runner::FileServer;
use huxflux_sandbox::Tool;
use tokio::sync::watch;
use url::Url;

use crate::{
    cli_api::http_client,
    cli_import::ImportArguments,
    cli_install::InstallArguments,
    cli_own_releases::{KEY, PLACE},
    cli_pairing::RunnerArguments,
    cli_plugins::PluginLimits,
    cli_sandboxes::{IN_SANDBOX, SHARED_LOGINS},
    cli_service::ServiceCommand,
    cli_settings_file::{OwnUpdates, SettingsFile},
    cli_uninstall::UninstallArguments,
};

const DEFAULT_ADDRESS: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 4380);

/// Runs coding agents on your machines. Without a command, it starts everything on this computer.
#[derive(Debug, Parser)]
#[command(name = "huxflux", version = running_text())]
pub(crate) struct Arguments {
    /// The folder for settings and data [default: .huxflux in your home folder]
    #[arg(long, env = "HUXFLUX_HOME", global = true)]
    home: Option<PathBuf>,
    /// The address the hub listens on [default: 127.0.0.1:4380]
    #[arg(long, env = "HUXFLUX_LISTEN", global = true)]
    pub(crate) listen: Option<SocketAddr>,
    /// The hub to use, if it isn't on this computer
    #[arg(long, env = "HUXFLUX_HUB", global = true)]
    hub: Option<Url>,
    /// What to log, such as `debug` or `huxflux_hub=debug`
    #[arg(long, env = "HUXFLUX_LOG", global = true, default_value = "info")]
    pub(crate) log: String,
    /// Stop when the standard input ends
    #[arg(long, global = true, hide = true)]
    pub(crate) has_parent: bool,
    /// Write to a file, because nobody sees the standard error
    #[arg(long, global = true, hide = true)]
    pub(crate) in_background: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

impl Arguments {
    pub(crate) fn home(&self) -> anyhow::Result<PathBuf> {
        match &self.home {
            Some(home) => Ok(std::path::absolute(home)?),
            None => Ok(home_dir().context("there is no home folder, so --home is needed")?.join(".huxflux")),
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Start the hub and a runner on this computer
    Start,
    /// Set Huxflux up on this computer, or repair and update it
    Install(InstallArguments),
    /// Take Huxflux off this computer
    Uninstall(UninstallArguments),
    /// Start only the hub
    Hub,
    /// Start only the runner, which runs agents on this computer
    Runner(RunnerArguments),
    /// Start with this computer and run in the background
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// Create a code that adds a machine or a client to the hub on this computer
    Pair { device: Device },
    /// Make the hub on this computer reachable from anywhere, or show a QR code that adds an app
    Remote {
        /// The address of the relay to use from now on, or `off`
        relay: Option<String>,
        /// Show a link that opens this web page, for a browser instead of an app
        #[arg(long, conflicts_with = "relay")]
        page: Option<Url>,
        /// Let agent systems outside reach this hub with a key, at a web address of the relay
        #[arg(long, conflicts_with_all = ["relay", "page"])]
        outside: Option<crate::cli_remote::Switch>,
        /// Who gives out the certificates for that address, if not Let's Encrypt: the address of an ACME directory
        #[arg(long, requires = "outside")]
        issuer: Option<Url>,
    },
    /// Move your repositories, conversations and tasks here from the earlier version of Huxflux on this computer
    Import(ImportArguments),
    /// Help for authors of plugins
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },
    /// Delete the saved passwords and keys, for when `hub.key` is lost. Everything else stays.
    ForgetSecrets,
    /// Save a file with what is known about problems on this computer. Nothing is sent to anyone.
    Diagnose {
        /// Where to save it [default: huxflux-diagnostics.txt here]
        to: Option<PathBuf>,
    },
    /// Print the description of the API
    Openapi,
}

#[derive(Debug, Subcommand)]
pub(crate) enum PluginCommand {
    /// Run a plugin from its folder or archive with its limits, and check that it follows the protocol
    Check { from: PathBuf },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Device {
    /// Runs agents
    Machine,
    /// Uses the API
    Client,
}

/// Read once, when the program starts.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) home: PathBuf,
    pub(crate) listen: SocketAddr,
    pub(crate) hub: Url,
    /// Where the hub is on this computer, if a relay is between them.
    pub(crate) reached_at: Option<Url>,
    pub(crate) address: Option<Url>,
    linux_programs: Option<PathBuf>,
    path: Vec<PathBuf>,
    harnesses: Harnesses,
    programs: BTreeMap<String, PathBuf>,
    files: Limits,
    browser: (Programs, Option<Driver>),
    updates: Option<OwnUpdates>,
}

impl Settings {
    pub(crate) async fn load(arguments: &Arguments) -> anyhow::Result<Self> {
        let home = arguments.home()?;
        let path = home.join("settings.json");
        let file = match tokio::fs::read(&path).await {
            Ok(text) => serde_json::from_slice(&text).with_context(|| path.display().to_string())?,
            Err(error) if error.kind() == ErrorKind::NotFound => SettingsFile::default(),
            Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
        };
        let listen = arguments.listen.or(file.listen).unwrap_or(DEFAULT_ADDRESS);
        let hub = match arguments.hub.clone().or(file.hub) {
            Some(hub) => hub,
            None => Url::parse(&url(listen))?,
        };
        let mut harnesses = Harnesses::built_in().map_err(|error| anyhow::anyhow!("{error}"))?;
        harnesses
            .add(&serde_json::to_string(&file.harnesses)?)
            .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;
        let path = var_os("PATH").map(|path| split_paths(&path).collect()).unwrap_or_default();
        Ok(Self {
            home,
            listen,
            hub,
            reached_at: None,
            address: file.address,
            linux_programs: file.linux_programs,
            path,
            harnesses,
            programs: file.programs,
            files: file.files.limits(),
            browser: (file.browser, file.browser_driver),
            updates: file.updates,
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(home: &std::path::Path, hub: &str) -> Self {
        Self {
            home: home.into(),
            listen: DEFAULT_ADDRESS,
            hub: hub.parse().unwrap(),
            reached_at: None,
            address: None,
            linux_programs: None,
            path: Vec::new(),
            harnesses: Harnesses::built_in().unwrap(),
            programs: BTreeMap::new(),
            files: Limits::default(),
            browser: Default::default(),
            updates: None,
        }
    }

    /// Where new versions come from.
    pub(crate) fn source(&self) -> anyhow::Result<Source> {
        let own = |own: &OwnUpdates| Source::new(own.from.clone(), vec![Key::new(&own.key)?]);
        let source =
            self.updates.as_ref().map_or_else(|| Source::new(PLACE.parse()?, vec![Key::new(KEY)?]), own);
        source.map_err(|error| anyhow::anyhow!("updates: {error}"))
    }

    /// All known coding agents.
    pub(crate) fn harnesses(&self) -> impl Iterator<Item = &Harness> {
        self.harnesses.all()
    }

    pub(crate) fn path(&self) -> &[PathBuf] {
        &self.path
    }

    /// Where requests to the hub go.
    pub(crate) fn hub_address(&self) -> &Url {
        self.reached_at.as_ref().unwrap_or(&self.hub)
    }

    pub(crate) fn hub(&self) -> huxflux_hub::Settings {
        huxflux_hub::Settings { home: self.home.join("hub"), listen: self.listen, files: self.files }
    }

    pub(crate) fn runner(&self, token: watch::Receiver<Token>) -> anyhow::Result<huxflux_runner::Setup> {
        let mut setup =
            huxflux_runner::Setup::new(self.runner_home(), self.path.clone(), self.harnesses.clone());
        setup.programs.clone_from(&self.programs);
        (setup.browser, setup.driver) = self.browser.clone();
        let http = http_client(self.hub_address())?;
        let hub = self.hub_address().as_str().trim_end_matches('/').to_owned();
        setup.tools_url = Some(format!("{hub}/v1/mcp"));
        setup.files = Some(FileServer { http: http.clone(), hub, token });
        let program = hux()?;
        setup.user_home = home_dir().context("there is no home folder")?;
        if let Some(shell) = var_os("SHELL").map(PathBuf::from).filter(|shell| shell.is_absolute()) {
            setup.shell = shell;
        }
        // The hub's database and its keys are there too.
        setup.private = vec![self.home.clone()];
        setup.sandbox = var_os(IN_SANDBOX).map(|kind| match kind.to_str() {
            Some("cloud") => RunsIn::CloudSandbox,
            _ => RunsIn::LocalSandbox,
        });
        setup.logins = var_os(SHARED_LOGINS).map(PathBuf::from);
        // Missing only if someone copied `huxflux` alone. Agents that need it then say so.
        if program.is_file() {
            setup.restricted = Some(self.restricted(program.clone()));
            setup.hux = Some(huxflux_runner::Hux { program, http });
        }
        Ok(setup)
    }

    pub(crate) fn supplies(&self) -> anyhow::Result<Supplies> {
        let own = || Ok::<_, std::io::Error>(running_program()?.with_file_name(""));
        let programs = self.linux_programs.clone().map_or_else(own, Ok)?;
        Ok(Supplies { programs, harnesses: self.harness_hosts() })
    }

    pub(crate) fn plugin_limits(&self) -> anyhow::Result<PluginLimits> {
        let helper = hux()?;
        let supplies = self.supplies()?;
        Ok(PluginLimits {
            tool: helper.is_file().then(|| self.restricted(helper)),
            path: self.path.clone(),
            user_home: home_dir().context("there is no home folder")?,
            private: self.home.clone(),
            scratch: self.home.join("restricted-plugins"),
            programs: ["huxflux", "hux"].map(|name| supplies.programs.join(name)).to_vec(),
            hub: (self.listen.ip().to_string(), self.listen.port()),
        })
    }

    /// Of the coding agents that can share only their login.
    pub(crate) fn shared_logins(&self) -> Vec<Login> {
        let login = |harness: &Harness| {
            let closed = harness.shared_login.as_ref()?.closed.clone();
            Some(Login { name: harness.name.clone(), closed })
        };
        self.harnesses.all().filter_map(login).collect()
    }

    /// The services that the known coding agents need.
    pub(crate) fn harness_hosts(&self) -> Vec<Host> {
        let needs = self.harnesses.all().filter_map(|harness| harness.needs.as_ref());
        needs.flat_map(|needs| needs.hosts.clone()).collect()
    }

    /// It is there on every Mac. On Linux, the user may have to install it, which its check says.
    fn restricted(&self, helper: PathBuf) -> Tool {
        let on_mac = cfg!(target_os = "macos").then(|| "/usr/bin/sandbox-exec".into());
        let on_linux = || self.path.iter().map(|folder| folder.join("bwrap")).find(|path| path.is_file());
        let program = on_mac.or_else(on_linux).unwrap_or_else(|| "bwrap".into());
        Tool { program, helper, helper_arguments: Vec::new(), certificates: None }
    }

    pub(crate) fn runner_home(&self) -> PathBuf {
        self.home.join("runner")
    }
}

/// Next to this program, also if the user started it through a link.
fn hux() -> std::io::Result<PathBuf> {
    Ok(running_program()?.with_file_name(format!("hux{EXE_SUFFIX}")))
}

/// Where a program on this computer reaches a hub that listens on `address`.
pub(crate) fn url(mut address: SocketAddr) -> String {
    match address {
        SocketAddr::V4(v4) if v4.ip().is_unspecified() => address.set_ip(Ipv4Addr::LOCALHOST.into()),
        SocketAddr::V6(v6) if v6.ip().is_unspecified() => address.set_ip(Ipv6Addr::LOCALHOST.into()),
        _ => {}
    }
    format!("http://{address}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> watch::Receiver<Token> {
        watch::Sender::new("token".to_owned().into()).subscribe()
    }

    async fn load(file: Option<&str>, arguments: &[&str]) -> anyhow::Result<Settings> {
        let home = tempfile::tempdir()?;
        if let Some(file) = file {
            tokio::fs::write(home.path().join("settings.json"), file).await?;
        }
        let home = home.path().to_str().unwrap();
        let arguments = [&["huxflux", "--home", home], arguments].concat();
        Settings::load(&Arguments::try_parse_from(arguments)?).await
    }

    #[tokio::test]
    async fn arguments_go_before_the_file_and_the_file_before_defaults() {
        let file = Some(
            r#"{ "listen": "127.0.0.1:5000", "programs": { "claude": "/opt/claude" },
            "files": { "max_file_mb": 1 } }"#,
        );
        for (file, arguments, expected) in [
            (None, vec![], "127.0.0.1:4380"),
            (file, vec![], "127.0.0.1:5000"),
            (file, vec!["--listen", "127.0.0.1:6000"], "127.0.0.1:6000"),
        ] {
            let settings = load(file, &arguments).await.unwrap();
            assert_eq!(settings.hub().listen.to_string(), expected);
            assert_eq!(settings.hub.as_str(), format!("http://{expected}/"));
            assert_eq!(
                settings.runner(token()).unwrap().tools_url.unwrap(),
                format!("http://{expected}/v1/mcp")
            );
        }
        let limits = load(file, &[]).await.unwrap().hub().files;
        assert_eq!(limits, Limits { max_file: 1024 * 1024, ..Limits::default() });
        let setup = load(file, &[]).await.unwrap().runner(token()).unwrap();
        assert_eq!(setup.programs["claude"], PathBuf::from("/opt/claude"));
    }

    #[tokio::test]
    async fn updates_come_from_us_or_from_where_the_user_says() {
        assert!(load(None, &[]).await.unwrap().source().is_ok());
        let source = |from: &str| format!(r#"{{ "updates": {{ "from": "{from}", "key": "{KEY}" }} }}"#);
        for (from, is_fine) in [("https://example.com/huxflux", true), ("http://example.com", false)] {
            let settings = load(Some(&source(from)), &[]).await.unwrap();
            assert_eq!(settings.source().is_ok(), is_fine, "{from}");
        }
    }

    #[tokio::test]
    async fn mistakes_in_the_file_are_not_ignored() {
        for file in ["{", r#"{ "lisen": "127.0.0.1:1" }"#, r#"{ "harnesses": [{ "name": "x" }] }"#] {
            let error = load(Some(file), &[]).await.unwrap_err();
            assert!(format!("{error:#}").contains("settings.json"), "{error:#}");
        }
    }

    #[test]
    fn a_hub_that_listens_everywhere_is_reached_locally() {
        assert_eq!(url("0.0.0.0:80".parse().unwrap()), "http://127.0.0.1:80");
        assert_eq!(url("[::]:80".parse().unwrap()), "http://[::1]:80");
        assert_eq!(url("192.168.1.2:80".parse().unwrap()), "http://192.168.1.2:80");
    }
}
