use std::{collections::BTreeSet, io::stderr, net::SocketAddr};

use anyhow::Context;
use clap::Parser;
use huxflux_relay::{GRACE, Limits, Relay, routes};
use tokio::{net::TcpListener, select, time::sleep};
use tracing_subscriber::EnvFilter;

/// Connects apps with hubs that have no public address. Put it behind something that provides HTTPS.
#[derive(Debug, Parser)]
#[command(name = "huxflux-relay", version)]
struct Arguments {
    /// The address to listen on
    #[arg(long, env = "HUXFLUX_RELAY_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,
    /// The addresses of the hubs that may use it, separated by commas [default: any hub]
    #[arg(long, env = "HUXFLUX_RELAY_HUBS", value_delimiter = ',')]
    hubs: Vec<String>,
    /// How many hubs can be connected at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_HUBS", default_value_t = Limits::default().hubs)]
    max_hubs: usize,
    /// How many connections each hub can have at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_CONNECTIONS", default_value_t = Limits::default().connections)]
    max_connections: usize,
    /// What to log, such as `debug`
    #[arg(long, env = "HUXFLUX_RELAY_LOG", default_value = "info")]
    log: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let filter = EnvFilter::try_new(&arguments.log).context("--log")?;
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(stderr).init();
    let allowed: BTreeSet<String> = arguments.hubs.into_iter().filter(|hub| !hub.is_empty()).collect();
    let relay = Relay::new(Limits {
        hubs: arguments.max_hubs,
        connections: arguments.max_connections,
        allowed: (!allowed.is_empty()).then_some(allowed),
    });
    let listener = TcpListener::bind(arguments.listen).await?;
    tracing::info!("listening on {}", listener.local_addr()?);
    let stopping = relay.clone();
    let serving = axum::serve(listener, routes(relay)).with_graceful_shutdown(async move {
        stop_requested().await;
        stopping.stop();
    });
    let too_long = async {
        stop_requested().await;
        sleep(GRACE).await;
    };
    select! { result = serving => result?, () = too_long => {} }
    Ok(())
}

async fn stop_requested() {
    let interrupted = tokio::signal::ctrl_c();
    #[cfg(unix)]
    if let Ok(mut terminated) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        select! { _ = interrupted => {}, _ = terminated.recv() => {} }
        return;
    }
    interrupted.await.ok();
}
