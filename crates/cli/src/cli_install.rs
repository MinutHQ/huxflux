//! Sets Huxflux up on this computer, or repairs and updates it. The script that the user copies into the terminal
//! downloads a program and runs this.

use std::{
    env::home_dir,
    io::{IsTerminal, stdin},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, bail, ensure};
use huxflux_releases::{Channel, Programs, Release, Source, Version, trial};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    process::Command,
    task::spawn_blocking,
    time::{Instant, sleep},
};

use crate::{
    cli_api::HubApi,
    cli_found::Found,
    cli_service::{State, state},
    cli_settings::Settings,
    cli_switch::TO_START,
    cli_terminal::{Ready, Terminal},
    qr_code,
};

const LOOK_EVERY: Duration = Duration::from_millis(200);
/// After an update, the hub starts a second time once no agent works.
const TO_COME_BACK: Duration = Duration::from_secs(20);

/// Running it again repairs and updates, and keeps all data
#[derive(Debug, clap::Args)]
pub(crate) struct InstallArguments {
    /// Install beta versions, which get new things first
    #[arg(long)]
    beta: bool,
    /// Ask nothing, and start with this computer
    #[arg(long, conflicts_with = "no_start")]
    yes: bool,
    /// Ask nothing, and start nothing
    #[arg(long)]
    no_start: bool,
    /// What was downloaded already
    #[arg(long, hide = true)]
    archive: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Updates {
    version: String,
    cannot: Option<String>,
    problem: Option<String>,
    last: Option<LastUpdate>,
}

#[derive(Deserialize)]
struct LastUpdate {
    to: String,
    problem: Option<String>,
}

#[expect(clippy::print_stdout, reason = "for the user")]
pub(crate) async fn install(
    settings: &Settings,
    arguments: &InstallArguments,
    listen: Option<SocketAddr>,
) -> anyhow::Result<()> {
    let user_home = home_dir().context("there is no home folder")?;
    let (programs, source) = (Programs::new(&settings.home), settings.source()?);
    let channel = if arguments.beta { Channel::Beta } else { Channel::Stable };
    let newest = source.newest(channel).await.map_err(plain)?;
    let (release, _) = newest.context("There is no version to install yet.")?;
    let (before, program) = (programs.current().await, programs.link().join("huxflux"));
    add(&programs, &source, &release, arguments.archive.as_ref()).await?;
    // An update goes through the hub, which can go back if the new version fails.
    if before.as_ref().is_none_or(|before| *before == release.version) {
        programs.make_current(&release.version).await.map_err(plain)?;
    }
    let next = before.as_ref().filter(|before| **before < release.version);
    let next = next.map(|_| format!(", and {} is ready", release.version)).unwrap_or_default();
    let version = before.as_ref().unwrap_or(&release.version);
    println!("\nHuxflux {version} is installed{next}.\n\nOn this computer:");
    let found = Found::look(settings, &user_home).await;
    println!("  {}\n", found.lines().join("\n  "));

    let ready = Terminal::of_user(&user_home, settings.path()).add(&program).await;
    let at = state(settings).await.unwrap_or(State::Off { is_set_up: false });
    let is_asked = !arguments.yes && !arguments.no_start && stdin().is_terminal();
    let is_wanted = match at {
        State::Elsewhere => false,
        State::Off { is_set_up: false } if is_asked => agrees("Start Huxflux with this computer?").await?,
        State::InBackground | State::Off { .. } => !arguments.no_start,
    };
    let is_ours = before.is_some() && matches!(at, State::InBackground);
    let mut runs = !matches!(at, State::Off { .. });
    if is_wanted && !is_ours {
        match start_with_computer(settings, &program, listen).await {
            Ok(said) => {
                println!("✓ {said}");
                runs = true;
            }
            Err(error) => println!("! It can't start with this computer: {error:#}"),
        }
    }
    println!("{}", how_to_start(ready, &user_home));
    if !runs {
        println!("→ `huxflux` starts it.");
    }
    if let Some(before) = before.filter(|before| *before < release.version) {
        ensure!(runs, "Version {before} stays until Huxflux runs. Start it, and then run this again.");
        update(settings, channel, &release.version).await?;
        println!("✓ Updated from {before} to {}. Agents went on working.", release.version);
    }
    if found.has_earlier() {
        println!("→ `huxflux import` shows what can come here from the earlier Huxflux.");
    }
    if runs && stdin().is_terminal() {
        println!("{}", for_phone(settings).await?);
    }
    Ok(())
}

async fn add(
    programs: &Programs,
    source: &Source,
    release: &Release,
    archive: Option<&PathBuf>,
) -> anyhow::Result<()> {
    if let Some(archive) = archive {
        match programs.add_archive(archive, release).await {
            // Another version can have come out since it was downloaded.
            Err(error) if error.code() == "update_damaged" => {}
            added => return added.map_err(plain),
        }
    }
    programs.add(source, release, |_| ()).await.map_err(plain)
}

fn plain(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

/// Yes is the usual answer.
#[expect(clippy::print_stdout, reason = "for the user")]
pub(crate) async fn agrees(question: &str) -> anyhow::Result<bool> {
    println!("{question} [Y/n]");
    Ok(!matches!(answer().await?.as_str(), "n" | "no"))
}

/// In small letters. Fails when the terminal is closed.
pub(crate) async fn answer() -> anyhow::Result<String> {
    let (size, line) = spawn_blocking(|| {
        let mut line = String::new();
        stdin().read_line(&mut line).map(|size| (size, line))
    })
    .await??;
    ensure!(size > 0, "Nobody answered.");
    Ok(line.trim().to_lowercase())
}

/// Through the installed program, because the service starts whatever set it up.
async fn start_with_computer(
    settings: &Settings,
    program: &PathBuf,
    listen: Option<SocketAddr>,
) -> anyhow::Result<String> {
    let mut command = Command::new(program);
    command.args(["service", "install", "--home"]).arg(&settings.home).stdin(Stdio::null());
    if let Some(listen) = listen {
        command.args(["--listen", &listen.to_string()]);
    }
    let output = command.output().await?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim().trim_start_matches("Error: "));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().replace('\n', "\n  "))
}

fn how_to_start(ready: anyhow::Result<Ready>, user_home: &Path) -> String {
    let short = |path: &Path| {
        let in_home = path.strip_prefix(user_home).map(|rest| format!("~/{}", rest.display()));
        in_home.unwrap_or_else(|_| path.display().to_string())
    };
    match ready {
        Ok(Ready::Now) => "✓ The command `huxflux` works in your terminal.".into(),
        Ok(Ready::InNewTerminal(profile)) => {
            format!(
                "✓ The command `huxflux` works in new terminals, because of a new line in {}.",
                short(&profile)
            )
        }
        Ok(Ready::Another(first)) => format!(
            "! `huxflux` in a terminal is another program, {}. Remove that one, and then run this again.",
            short(&first)
        ),
        Err(error) => format!("! The command `huxflux` can't be added to your terminal: {error:#}"),
    }
}

/// Returns once the hub runs the new version, and has kept it.
async fn update(settings: &Settings, channel: Channel, version: &Version) -> anyhow::Result<()> {
    let hub = HubApi::on_this_computer(settings).await?;
    if channel == Channel::Beta {
        hub.send("v1/updates", &json!({ "channel": channel })).await?;
    }
    if let Some(why) = hub.snapshot::<Updates>("v1/updates").await?.cannot {
        bail!(why);
    }
    hub.send("v1/updates/look", &json!({})).await?;
    let version = version.to_string();
    hub.send("v1/updates/install", &json!({ "version": version, "when": "now" })).await?;
    let until = Instant::now() + TO_START + trial();
    while Instant::now() < until {
        sleep(LOOK_EVERY).await;
        // Nobody answers while it changes.
        let Ok(now) = hub.snapshot::<Updates>("v1/updates").await else { continue };
        match now.last.filter(|last| last.to == version) {
            Some(LastUpdate { problem: Some(problem), .. }) => {
                bail!("Version {version} doesn't work here, so {} runs again. {problem}", now.version)
            }
            Some(_) if now.version == version => return Ok(()),
            _ => {}
        }
        if let Some(problem) = now.problem {
            bail!(problem);
        }
    }
    bail!("The update takes longer than expected. `huxflux service status` shows whether it runs.")
}

async fn for_phone(settings: &Settings) -> anyhow::Result<String> {
    let until = Instant::now() + TO_COME_BACK;
    loop {
        match ask_for_phone(settings).await {
            Err(_) if Instant::now() < until => sleep(LOOK_EVERY).await,
            said => return said,
        }
    }
}

async fn ask_for_phone(settings: &Settings) -> anyhow::Result<String> {
    let hub = HubApi::on_this_computer(settings).await?;
    if hub.remote().await?.state != "connected" {
        return Ok("→ `huxflux remote <relay>` connects your phone, from anywhere.".into());
    }
    let code = qr_code(&hub.create_link().await?)?;
    Ok(format!("\nScan this with the app on your phone:\n{code}"))
}
