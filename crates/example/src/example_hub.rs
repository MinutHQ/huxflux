//! The real hub and one machine, both in this program.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::Context;
use huxflux_harness::Harnesses;
use huxflux_hub::{Hub, Limits, Settings, built_in_deciders, built_in_ways, local_token_file};
use huxflux_kernel::{Service, Token};
use huxflux_pulls::CodeHosts;
use huxflux_runner::{FileServer, Runner, Setup};
use huxflux_sandboxes::Kinds;
use huxflux_store::Clock;
use huxflux_testkit::{
    Client, Events, OtherSystem,
    fake_agent::{PACE, SWITCH},
};
use serde_json::json;
use tokio::{sync::watch, task::JoinHandle, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{
    example_clean::{Folder, HOME},
    example_hosts::{ExampleSandboxes, Hosts},
    example_link,
};

/// What agents can use. `commands` lets it offer some.
const QUIRKS: &str = "commands,forks,knows-limits";

/// The page that says to other systems who signs in.
pub(crate) const LINKS_CLIENT: &str = include_str!("../../links/client.json");

pub(crate) struct Example {
    pub(crate) address: SocketAddr,
    /// The app on the same computer.
    pub(crate) client: Client,
    /// Where its runner is.
    pub(crate) machine: String,
    pub(crate) token: String,
    pub(crate) clock: Clock,
    pub(crate) hosts: Hosts,
    /// The agent system that the user links in the story.
    pub(crate) other: OtherSystem,
    pub(crate) folder: PathBuf,
    stop: CancellationToken,
    tasks: Vec<JoinHandle<anyhow::Result<()>>>,
}

impl Example {
    pub(crate) async fn start(folder: &Folder, listen: SocketAddr, clock: Clock) -> anyhow::Result<Self> {
        let folder = folder.path().to_owned();
        let hosts = Hosts::new(&clock);
        let home = folder.join("hub");
        let settings = Settings { home: home.clone(), listen, files: Limits::default() };
        let other = OtherSystem::start(LINKS_CLIENT).await;
        other.lists_no_more("helper");
        other.has_bot("planner", "Planner");
        let sandboxes = Arc::new(ExampleSandboxes::new());
        let hub = Hub::open_with_clock(settings, clock.clone())
            .await?
            .with_link_page(other.client_page())
            .with_code_hosts(CodeHosts::new(hosts.all()))
            .with_sandboxes(Kinds::new(vec![sandboxes.clone()]))
            .with_ways(built_in_ways(&home).await?)
            .with_deciders(built_in_deciders()?);
        let (address, stop) = (hub.address(), CancellationToken::new());
        let mut tasks = vec![tokio::spawn(hub.run(stop.clone().cancelled_owned()))];
        let token = read_token(&home).await?;
        let client = Client::new(&format!("http://{address}"), Some(token.clone()));
        let mut events = client.follow("?after=0").await;
        // One after the other, or the hub sometimes tells about both at once. The story counts events.
        needs_you(&mut events).await?;
        sandboxes.open();
        needs_you(&mut events).await?;
        let (machine, runner_token) = client.pair_machine("Studio computer").await;
        let (runner, buffer) = Runner::open(setup(&folder, address, &runner_token)?)?;
        tasks.push(tokio::spawn(Box::new(buffer).run(stop.clone())));
        let (hub, stopped) = (address.to_string(), stop.clone());
        tasks.push(tokio::spawn(async move {
            let ended = tokio::select! {
                () = stopped.cancelled() => return Ok(()),
                ended = example_link::connect(&runner, &hub, &runner_token) => ended,
            };
            // When everything stops, the others can be faster.
            if stopped.is_cancelled() { Ok(()) } else { ended.context("the runner") }
        }));
        // The scripted agents do nothing that could do harm.
        let access = json!({ "scope": "default", "access": { "runs_in": "machine", "level": "full" } });
        client.post("/v1/access", &access).await;
        Ok(Self { address, client, machine, token, clock, hosts, other, folder, stop, tasks })
    }

    /// Returns once everything has ended.
    pub(crate) async fn stop(self) -> anyhow::Result<()> {
        self.stop.cancel();
        for task in self.tasks {
            task.await??;
        }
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

fn setup(folder: &Path, hub: SocketAddr, token: &str) -> anyhow::Result<Setup> {
    let program = std::env::current_exe()?;
    // In the story, the second one has reached its usage limit, which counts for all its chats.
    let agents = [("scripted", "Scripted agent"), ("other", "Other scripted agent")].map(|(name, title)| {
        json!({
            "name": name, "title": title, "program": program,
            "environment": { SWITCH: QUIRKS, PACE: pace(folder) },
        })
    });
    let mut harnesses = Harnesses::default();
    harnesses.add(&json!(agents).to_string()).map_err(|error| anyhow::anyhow!("{error}"))?;
    let path = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect());
    let mut setup = Setup::new(folder.join("runner"), path.unwrap_or_default(), harnesses);
    setup.user_home = folder.join(HOME);
    setup.tools_url = Some(format!("http://{hub}/v1/mcp"));
    let http = reqwest::Client::builder().no_proxy().build()?;
    let token = watch::channel(Token::from(token.to_owned())).1;
    setup.files = Some(FileServer { http, hub: format!("http://{hub}"), token });
    Ok(setup)
}
