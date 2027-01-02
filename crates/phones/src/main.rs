use std::{env, io::stderr, net::SocketAddr, path::PathBuf, time::Duration};

use anyhow::Context;
use clap::Parser;
use huxflux_phones::{Apps, Clock, GRACE, Limits, Phones, Secret, Settings, serve};
use tokio::{net::TcpListener, select, time::sleep};
use tracing_subscriber::EnvFilter;
use url::Url;

const TIDY_EVERY: Duration = Duration::from_mins(1);
const SECRET: &str = "HUXFLUX_PUSH_SECRET";

/// Passes encrypted notifications from hubs on to phones. Put it behind something that provides HTTPS.
///
/// `HUXFLUX_PUSH_SECRET` has to be 32 random bytes as Base64, such as from `openssl rand -base64 32`.
#[derive(Debug, Parser)]
#[command(name = "huxflux-push", version)]
struct Arguments {
    /// The address to listen on
    #[arg(long, env = "HUXFLUX_PUSH_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,
    /// Where hubs reach it, such as `https://push.example.com`
    #[arg(long, env = "HUXFLUX_PUSH_URL")]
    url: Url,
    /// A JSON file with your apps and where their keys are
    #[arg(long, env = "HUXFLUX_PUSH_APPS")]
    apps: PathBuf,
    /// Where it keeps which address belongs to which phone
    #[arg(long, env = "HUXFLUX_PUSH_FILE", default_value = "push.db")]
    file: PathBuf,
    /// How many phones it remembers
    #[arg(long, env = "HUXFLUX_PUSH_MAX_PHONES", default_value_t = Limits::default().phones)]
    max_phones: u64,
    /// How many messages it passes on each second
    #[arg(long, env = "HUXFLUX_PUSH_MAX_PER_SECOND", default_value_t = Limits::default().total)]
    max_per_second: u32,
    /// What to log, such as `debug`
    #[arg(long, env = "HUXFLUX_PUSH_LOG", default_value = "info")]
    log: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let filter = EnvFilter::try_new(&arguments.log).context("--log")?;
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(stderr).init();
    let settings = Settings {
        url: arguments.url,
        apps: Apps::read(&arguments.apps).await?,
        secret: Secret::new(&secret()?).context(SECRET)?,
        file: arguments.file,
        limits: Limits { phones: arguments.max_phones, total: arguments.max_per_second },
        clock: Clock::default(),
    };
    let phones = Phones::open(settings).await?;
    let listener = TcpListener::bind(arguments.listen).await?;
    tracing::info!("listening on {}", listener.local_addr()?);
    let serving = serve(listener, phones.clone(), stop_requested());
    let too_long = async {
        stop_requested().await;
        sleep(GRACE).await;
    };
    let tidying = async {
        loop {
            if let Err(error) = phones.tidy().await {
                tracing::error!("tidying up failed: {error}");
            }
            sleep(TIDY_EVERY).await;
        }
    };
    select! { result = serving => result?, () = too_long => {}, () = tidying => {} }
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "as an argument, others on the computer could see it")]
fn secret() -> anyhow::Result<String> {
    env::var(SECRET).with_context(|| format!("{SECRET} is missing"))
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
