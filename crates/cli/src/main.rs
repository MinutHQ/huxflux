//! The `huxflux` program: starts the hub and a runner, and pairs devices.

mod cli_api;
mod cli_import;
mod cli_launchd;
mod cli_link;
mod cli_log;
mod cli_pairing;
mod cli_plugins;
mod cli_processes;
mod cli_relay;
mod cli_remote;
mod cli_sandboxes;
mod cli_service;
mod cli_settings;
mod cli_systemd;

use std::sync::Arc;

use anyhow::{Context, ensure};
use clap::Parser;
use huxflux_hub::{Hub, built_in_code_hosts, built_in_deciders, built_in_ways};
use huxflux_kernel::{Supervisor, is_protected};
use huxflux_runner::Runner;
use tokio::{io::AsyncReadExt, runtime, task::JoinSet};
use tracing_subscriber::EnvFilter;

use crate::{
    cli_api::HubApi,
    cli_link::Link,
    cli_log::Log,
    cli_processes::{GRACE, start},
    cli_relay::forward,
    cli_remote::{set_outside, use_relay},
    cli_service::Given,
    cli_settings::{Arguments, Command, PluginCommand, Settings},
};

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let filter = EnvFilter::try_new(&arguments.log).context("--log")?;
    let home = if arguments.in_background { Some(arguments.home()?) } else { None };
    let log = cli_log::begin(filter, home.as_deref())?;
    let is_logged = log.is_some();
    let runtime = runtime::Builder::new_multi_thread().enable_all().build()?;
    let result = runtime.block_on(run(arguments, log));
    if let (true, Err(error)) = (is_logged, &result) {
        tracing::error!("Huxflux ends: {error:#}");
    }
    // Reading the standard input can't be cancelled, and would keep the program open.
    runtime.shutdown_background();
    result
}

/// Two rows of the code in each line, dark on light in most terminals.
fn qr_code(text: &str) -> anyhow::Result<String> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::L)?;
    Ok(code.render::<qrcode::render::unicode::Dense1x2>().build())
}

#[expect(clippy::print_stdout, reason = "for the user, and for the process that started this one")]
async fn run(arguments: Arguments, log: Option<Log>) -> anyhow::Result<()> {
    let settings = Settings::load(&arguments).await?;
    let has_parent = arguments.has_parent;
    match arguments.command.unwrap_or(Command::Start) {
        Command::Start => start(&settings, &arguments.log, log, stop_requested(false)).await,
        Command::Hub => {
            let hub = Hub::open(settings.hub()).await?.with_code_hosts(built_in_code_hosts());
            let hub = hub.with_ways(built_in_ways(&settings.hub().home).await?);
            let hub = hub.with_deciders(built_in_deciders()?);
            let kinds = cli_sandboxes::kinds(&settings, hub.address()).await?;
            let hub = hub.with_supplies(settings.supplies()?, settings.address.clone());
            let hub = hub.with_sandboxes(kinds).with_plugins(Arc::new(settings.plugin_limits()?));
            println!("{}", cli_settings::url(hub.address()));
            hub.run(stop_requested(has_parent)).await
        }
        Command::Runner(given) => {
            let mut settings = settings;
            let mut forwarding = JoinSet::new();
            if let Ok(way) = settings.hub.as_str().parse() {
                settings.reached_at = Some(forward(way, &mut forwarding).await?);
            }
            let link = Link::prepare(&settings, given).await?;
            let (runner, buffer) = Runner::open(settings.runner(link.token())?)?;
            println!("ready");
            let link = link.with(runner);
            Supervisor::new(GRACE).with(buffer).with(link).run(stop_requested(has_parent)).await
        }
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
        Command::Openapi => {
            println!("{}", huxflux_hub::openapi()?);
            Ok(())
        }
    }
}

/// A process that was started by another one also stops when that one is gone.
async fn stop_requested(has_parent: bool) {
    let parent_gone = async {
        if !has_parent {
            return std::future::pending().await;
        }
        let mut buffer = [0; 64];
        while !matches!(tokio::io::stdin().read(&mut buffer).await, Ok(0) | Err(_)) {}
    };
    tokio::select! { () = parent_gone => {}, () = signal() => {} }
}

async fn signal() {
    #[cfg(unix)]
    let terminated = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => _ = signal.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminated = std::future::pending::<()>();
    tokio::select! {
        () = terminated => {}
        // An error means that this can't be listened for. Stopping at once would be worse.
        Err(_) = tokio::signal::ctrl_c() => std::future::pending().await,
        Ok(()) = tokio::signal::ctrl_c() => {}
    }
}
