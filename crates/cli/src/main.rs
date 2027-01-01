//! The `huxflux` program: starts the hub and a runner, and pairs devices.

mod cli_api;
mod cli_begin;
mod cli_crashes;
mod cli_diagnose;
mod cli_found;
mod cli_import;
mod cli_install;
mod cli_launchd;
mod cli_link;
mod cli_log;
mod cli_own_releases;
mod cli_pairing;
mod cli_plugins;
mod cli_processes;
mod cli_relay;
mod cli_remote;
mod cli_sandboxes;
mod cli_service;
mod cli_settings;
mod cli_settings_file;
mod cli_switch;
mod cli_systemd;
mod cli_terminal;
mod cli_uninstall;
mod cli_updates;

use std::sync::Arc;

use anyhow::{Context, ensure};
use clap::Parser;
use huxflux_hub::{Hub, built_in_code_hosts, built_in_deciders, built_in_ways};
use huxflux_kernel::{Supervisor, is_protected};
use huxflux_releases::running_text;
use huxflux_runner::Runner;
use tokio::{
    runtime,
    task::{JoinSet, spawn_blocking},
};
use tracing_subscriber::EnvFilter;

use crate::{
    cli_api::HubApi,
    cli_begin::Begun,
    cli_crashes::Crashes,
    cli_diagnose::diagnose,
    cli_link::Link,
    cli_processes::{GRACE, Stopped, start},
    cli_relay::forward,
    cli_remote::{set_outside, use_relay},
    cli_service::Given,
    cli_settings::{Arguments, Command, PluginCommand, Settings},
    cli_switch::start_again,
    cli_updates::{RunnerUpdates, ways},
};

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let filter = EnvFilter::try_new(&arguments.log).context("--log")?;
    let runtime = runtime::Builder::new_multi_thread().enable_all().build()?;
    let (begun, in_background) = {
        let _inside = runtime.enter();
        (Begun::new(&arguments, filter)?.map(Arc::new), arguments.in_background)
    };
    let result = runtime.block_on(run(arguments, begun.clone()));
    if let (true, Err(error)) = (in_background, &result) {
        tracing::error!("Huxflux ends: {error:#}");
    }
    if let Some((alone, begun)) = begun.as_ref().and_then(|begun| Some((begun.alone.as_ref()?, begun))) {
        alone.ended(result.as_ref().err(), &begun.log_file);
    }
    // Reading the standard input can't be cancelled, and would keep the program open.
    runtime.shutdown_background();
    match result? {
        Stopped::Asked => Ok(()),
        Stopped::ForUpdate(program) => start_again(&program),
    }
}

/// Two rows of the code in each line, dark on light in most terminals.
fn qr_code(text: &str) -> anyhow::Result<String> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::L)?;
    Ok(code.render::<qrcode::render::unicode::Dense1x2>().build())
}

async fn run(arguments: Arguments, begun: Option<Arc<Begun>>) -> anyhow::Result<Stopped> {
    let settings = Settings::load(&arguments).await;
    if let (Err(_), Some(begun), true) = (&settings, &begun, arguments.in_background) {
        Crashes::new(begun, &arguments.home()?, true).start_failed().await;
    }
    let settings = settings?;
    if let Some(begun) = begun {
        return keep_running(settings, arguments, &begun).await;
    }
    carry_out(settings, arguments).await?;
    Ok(Stopped::Asked)
}

#[expect(clippy::print_stdout, reason = "for the user")]
async fn carry_out(settings: Settings, arguments: Arguments) -> anyhow::Result<()> {
    match arguments.command.unwrap_or(Command::Start) {
        Command::Start | Command::Hub | Command::Runner(_) => Ok(()),
        Command::Install(install) => cli_install::install(&settings, &install, arguments.listen).await,
        Command::Uninstall(uninstall) => cli_uninstall::uninstall(&settings, &uninstall).await,
        Command::Service { command } => {
            let language = std::env::var_os("LANG").and_then(|language| language.into_string().ok());
            let given = Given { log: arguments.log, listen: arguments.listen, language };
            println!("{}", cli_service::run(&settings, command, given).await?);
            Ok(())
        }
        Command::Pair { device } => {
            let code = HubApi::on_this_computer(&settings).await?.create_code(device).await?;
            println!("{code}");
            Ok(())
        }
        Command::Remote { relay, page, outside, issuer } => {
            let hub = HubApi::on_this_computer(&settings).await?;
            if let Some(outside) = outside {
                return set_outside(&hub, outside, issuer).await;
            }
            if let Some(relay) = relay {
                return use_relay(&hub, relay).await;
            }
            ensure!(page.as_ref().is_none_or(is_protected), "the address of the page must start with https");
            let mut link = hub.create_link().await?;
            if let Some(mut page) = page {
                // What is after `#` stays in the browser, so whoever serves the page doesn't see it.
                page.set_fragment(Some(&link));
                link = page.into();
            }
            println!("{}\n{link}", qr_code(&link)?);
            Ok(())
        }
        Command::Import(arguments) => cli_import::import(&settings, &arguments).await,
        Command::Plugin { command: PluginCommand::Check { from } } => {
            cli_plugins::check(&settings, from).await
        }
        Command::ForgetSecrets => {
            huxflux_hub::forget_secrets(&settings.hub().home).await?;
            println!("Done. Credentials, keys of plugins, webhooks and the relay have to be set up again.");
            Ok(())
        }
        Command::Diagnose { to } => {
            println!("{}", spawn_blocking(move || diagnose(&settings.home, to)).await??);
            Ok(())
        }
        Command::Openapi => {
            println!("{}", huxflux_hub::openapi()?);
            Ok(())
        }
    }
}

/// Until it is asked to stop.
#[expect(clippy::print_stdout, reason = "for the process that started this one")]
async fn keep_running(settings: Settings, arguments: Arguments, begun: &Begun) -> anyhow::Result<Stopped> {
    let stop = begun.stop.clone();
    match arguments.command {
        Some(Command::Hub) => {
            let Some(hub) = stop.run_until_cancelled(open_hub(&settings, begun, arguments.has_parent)).await
            else {
                return Ok(Stopped::Asked);
            };
            let hub = hub?;
            println!("{}", cli_settings::url(hub.address()));
            begun.ready();
            hub.run(stop.cancelled()).await?;
        }
        Some(Command::Runner(given)) => {
            let mut settings = settings;
            let mut forwarding = JoinSet::new();
            if let Ok(way) = settings.hub.as_str().parse() {
                settings.reached_at = Some(forward(way, &mut forwarding).await?);
            }
            let Some(link) = stop.run_until_cancelled(Link::prepare(&settings, given)).await else {
                return Ok(Stopped::Asked);
            };
            let link = link?;
            let mut setup = settings.runner(link.token())?;
            // Next to a hub, that one finds them in the same folder.
            setup.blackbox = begun.alone.as_ref().map(|_| begun.blackbox.clone());
            let updates = RunnerUpdates::prepare(&settings, arguments.has_parent, stop.clone()).await?;
            let updates = Arc::new(updates);
            setup.updates = Some(Arc::<RunnerUpdates>::clone(&updates));
            running_text().clone_into(&mut setup.version);
            let (runner, buffer) = Runner::open(setup)?;
            println!("ready");
            begun.ready();
            let link = link.with(runner);
            Supervisor::new(GRACE).with(buffer).with(link).run(stop.cancelled()).await?;
            if let Some(next) = updates.next() {
                return Ok(Stopped::ForUpdate(next));
            }
        }
        _ => {
            let crashes = Crashes::new(begun, &settings.home, arguments.in_background);
            let log = begun.log.clone().context("there is no log")?;
            return start(&settings, &arguments.log, log, crashes, stop.cancelled()).await;
        }
    }
    Ok(Stopped::Asked)
}

async fn open_hub(settings: &Settings, begun: &Begun, has_parent: bool) -> anyhow::Result<Hub> {
    let hub = Hub::open(settings.hub()).await?.with_code_hosts(built_in_code_hosts());
    let hub = hub.with_ways(built_in_ways(&settings.hub().home).await?);
    let hub = hub.with_deciders(built_in_deciders()?);
    let kinds = cli_sandboxes::kinds(settings, hub.address()).await?;
    let hub = hub.with_supplies(settings.supplies()?, settings.address.clone());
    let (blackbox, log) = (begun.blackbox.clone(), Some(begun.log_file.clone()));
    let hub = hub.with_crashes(blackbox, log, Arc::clone(&begun.crash_saved));
    let hub = hub.with_updates(ways(settings, has_parent).await?);
    Ok(hub.with_sandboxes(kinds).with_plugins(Arc::new(settings.plugin_limits()?)))
}
