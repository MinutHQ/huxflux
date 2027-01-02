//! The real hub and one machine, both in this program.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use huxflux_harness::Harnesses;
use huxflux_hub::local_token_file;
use huxflux_kernel::Token;
use huxflux_runner::{FileServer, Setup};
use huxflux_sandbox::Tool;
use huxflux_store::Clock;
use huxflux_testkit::{
    Client, Events,
    fake_agent::{PACE, SWITCH},
    fake_saved::SAVED,
};
use serde_json::json;
use tokio::{sync::watch, time::sleep};

use crate::{
    example_clean::{Folder, HOME},
    example_hosts::{ExampleSandboxes, Hosts},
    example_parts::{HubParts, Part, start_runner},
    example_saved,
    example_updates::{FIRST, Updating},
};

/// What agents can use. `commands` lets it offer some.
const QUIRKS: &str = "commands,forks";

pub(crate) struct Example {
    pub(crate) address: SocketAddr,
    /// The app on the same computer.
    pub(crate) client: Client,
    /// Where its runner is.
    pub(crate) machine: String,
    pub(crate) token: String,
    pub(crate) folder: PathBuf,
    parts: HubParts,
    hub: Part,
    runner: Part,
    runner_token: String,
}

impl Example {
    pub(crate) async fn start(
        folder: &Folder,
        listen: SocketAddr,
        clock: Clock,
        updating: Option<Arc<Updating>>,
        has_limits: bool,
    ) -> anyhow::Result<Self> {
        let folder = folder.path().to_owned();
        let (hosts, sandboxes) = (Hosts::new(&clock), Arc::new(ExampleSandboxes::new()));
        let home = folder.join("hub");
        let parts = HubParts {
            clock,
            hosts,
            sandboxes,
            updating,
            has_limits,
            tells_doing: watch::Sender::new(false),
        };
        let (address, hub) = parts.start(&home, listen, FIRST).await?;
        let token = read_token(&home).await?;
        let client = Client::new(&format!("http://{address}"), Some(token.clone()));
        let mut events = client.follow("?after=0").await;
        // One after the other, or the hub sometimes tells about both at once. The story counts events.
        needs_you(&mut events).await?;
        parts.sandboxes.open();
        needs_you(&mut events).await?;
        let (machine, runner_token) = client.pair_machine("Studio computer").await;
        let setup = setup(&folder, address, &runner_token, &parts, FIRST)?;
        let runner = start_runner(setup, address, runner_token.clone())?;
        // The scripted agents do nothing that could do harm.
        let access = json!({ "scope": "default", "access": { "runs_in": "machine", "level": "full" } });
        client.post("/v1/access", &access).await;
        Ok(Self { address, client, machine, token, folder, parts, hub, runner, runner_token })
    }

    pub(crate) fn clock(&self) -> &Clock {
        &self.parts.clock
    }

    pub(crate) fn hosts(&self) -> &Hosts {
        &self.parts.hosts
    }

    /// The story is over. Agents that wait for that go on, and clients hear what they do.
    pub(crate) fn goes_on(&self) -> anyhow::Result<()> {
        std::fs::remove_dir(pace(&self.folder))?;
        std::fs::write(self.folder.join("goes-on"), "")?;
        self.parts.tells_doing.send_replace(true);
        Ok(())
    }

    /// Returns once everything has ended.
    pub(crate) async fn stop(mut self) -> anyhow::Result<()> {
        // The machine first, so it doesn't look for the hub.
        self.runner.stop().await?;
        self.hub.stop().await
    }

    pub(crate) async fn stop_hub(&mut self) -> anyhow::Result<()> {
        self.hub.stop().await
    }

    /// At the same address, with the same data.
    pub(crate) async fn start_hub(&mut self, version: &str) -> anyhow::Result<()> {
        self.hub = self.parts.start(&self.folder.join("hub"), self.address, version).await?.1;
        Ok(())
    }

    /// The machine starts again with another version.
    pub(crate) async fn change_machine(&mut self, version: &str) -> anyhow::Result<()> {
        self.runner.stop().await?;
        let setup = setup(&self.folder, self.address, &self.runner_token, &self.parts, version)?;
        self.runner = start_runner(setup, self.address, self.runner_token.clone())?;
        Ok(())
    }
}

/// As long as this folder exists, agents wait in it for the story.
pub(crate) fn pace(folder: &Path) -> PathBuf {
    folder.join("pace")
}

/// Until the hub tells that what waits for the user has changed.
async fn needs_you(events: &mut Events) -> anyhow::Result<()> {
    while let Some(event) = events.next_whenever().await {
        if event.kind == "needs_you.changed" {
            return Ok(());
        }
    }
    anyhow::bail!("the hub stopped")
}

async fn read_token(home: &Path) -> anyhow::Result<String> {
    for _ in 0..1000 {
        if let Ok(token) = tokio::fs::read_to_string(local_token_file(home)).await {
            return Ok(token);
        }
        sleep(Duration::from_millis(10)).await;
    }
    anyhow::bail!("the hub didn't start")
}

fn setup(
    folder: &Path,
    hub: SocketAddr,
    token: &str,
    parts: &HubParts,
    version: &str,
) -> anyhow::Result<Setup> {
    let (program, saved) = (std::env::current_exe()?, example_saved::write(folder)?);
    // In the story, the second one has reached its usage limit, which counts for all its chats.
    let mut agents =
        [("scripted", "Scripted agent"), ("other", "Other scripted agent")].map(|(name, title)| {
            json!({
                "name": name, "title": title, "program": program, "needs": {},
                "environment": { SWITCH: QUIRKS, PACE: pace(folder) },
            })
        });
    if let Some(environment) = agents[0].get_mut("environment") {
        environment[SAVED] = json!(saved);
    }
    let mut harnesses = Harnesses::default();
    harnesses.add(&json!(agents).to_string()).map_err(|error| anyhow::anyhow!("{error}"))?;
    let path = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect());
    let mut setup = Setup::new(folder.join("runner"), path.unwrap_or_default(), harnesses);
    setup.user_home = folder.join(HOME);
    setup.tools_url = Some(format!("http://{hub}/v1/mcp"));
    let http = reqwest::Client::builder().no_proxy().build()?;
    let token = watch::channel(Token::from(token.to_owned())).1;
    if let Some(updating) = &parts.updating {
        version.clone_into(&mut setup.version);
        setup.updates = Some(Arc::new(updating.for_machine()));
    }
    setup.restricted = if parts.has_limits { Some(restricted(&setup)?) } else { None };
    setup.files = Some(FileServer { http, hub: format!("http://{hub}"), token });
    Ok(setup)
}

/// Real limits, with this program as its own helper.
fn restricted(setup: &Setup) -> anyhow::Result<Tool> {
    let on_mac = cfg!(target_os = "macos").then(|| "/usr/bin/sandbox-exec".into());
    let on_linux = || setup.path.iter().map(|folder| folder.join("bwrap")).find(|path| path.is_file());
    Ok(Tool {
        program: on_mac.or_else(on_linux).unwrap_or_else(|| "bwrap".into()),
        helper: std::env::current_exe()?,
        helper_arguments: Vec::new(),
        certificates: None,
    })
}
