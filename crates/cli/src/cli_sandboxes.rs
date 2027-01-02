//! Connects the kinds of sandboxes with what holds their limits on this computer.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Context;
use huxflux_docker::{Docker, Exits, LOGINS, Opened, Program};
use huxflux_kernel::Result;
use huxflux_protocol::Host;
use huxflux_releases::running_program;
use huxflux_sandbox::{Credential, Exit, Rules};
use huxflux_sandboxes::{Blueprint, Kinds};
use url::Url;

use crate::cli_settings::{Settings, url};

/// Set to `local` or `cloud` in a sandbox, where agents need no further limits.
pub(crate) const IN_SANDBOX: &str = "HUXFLUX_SANDBOX";
/// Where the logins are that all sandboxes share.
pub(crate) const SHARED_LOGINS: &str = "HUXFLUX_LOGINS";

struct Ways {
    hub: SocketAddr,
    /// The services of all known coding agents, because any of them can work there.
    harnesses: Vec<Host>,
}

#[async_trait::async_trait]
impl Exits for Ways {
    async fn open(
        &self,
        blueprint: &Blueprint,
        folder: &Path,
        seen_at: &str,
        home: &str,
        programs: &str,
    ) -> Result<Opened> {
        let mut credentials = Vec::new();
        for (used, header) in &blueprint.credentials {
            let (hosts, variables) = (used.hosts.clone(), used.variables.clone());
            credentials.push(Credential::new(hosts, variables, &header.name, &header.value)?);
        }
        let rules = Rules {
            network: blueprint.limits.network.clone(),
            harness: self.harnesses.clone(),
            hub: Some((self.hub.ip().to_string(), self.hub.port())),
            credentials,
            named: Vec::new(),
            localhost: None,
        };
        let command = [
            &format!("{programs}/huxflux"),
            "--home",
            &format!("{home}/.huxflux"),
            "--hub",
            &Exit::hub_url(),
            "runner",
            "--name",
            &blueprint.name,
            "--token-file",
            &format!("{seen_at}/token"),
        ];
        let command = command.map(ToOwned::to_owned);
        let exit = Exit::open(rules, self.hub, folder, seen_at, Path::new(home), &command).await?;
        let mut environment = exit.environment.clone();
        environment.insert(IN_SANDBOX.into(), "local".into());
        environment.insert(SHARED_LOGINS.into(), LOGINS.into());
        Ok(Opened { environment, keep: Box::new(exit) })
    }
}

/// `address` is where the hub listens.
pub(crate) async fn kinds(settings: &Settings, address: SocketAddr) -> anyhow::Result<Kinds> {
    let program = running_program()?;
    let home = settings.hub().home;
    let reached: Url = url(address).parse()?;
    let hub = reached.socket_addrs(|| None)?.first().copied().context("the hub has no address")?;
    let program = Program {
        docker: "docker".into(),
        user: owner(&home).await?,
        folder: home.join("sandboxes"),
        logins: settings.shared_logins(),
        logins_folder: home.join("logins"),
        programs: program.parent().map(PathBuf::from).unwrap_or_default(),
    };
    let ways = Ways { hub, harnesses: settings.harness_hosts() };
    Ok(Kinds::new(vec![Arc::new(Docker::new(program, Box::new(ways)))]))
}

/// Who runs the hub, because its folder is theirs.
#[cfg(unix)]
async fn owner(home: &Path) -> anyhow::Result<(u32, u32)> {
    let about = tokio::fs::metadata(home).await?;
    Ok((std::os::unix::fs::MetadataExt::uid(&about), std::os::unix::fs::MetadataExt::gid(&about)))
}

#[cfg(not(unix))]
async fn owner(_: &Path) -> anyhow::Result<(u32, u32)> {
    Ok((1000, 1000))
}
