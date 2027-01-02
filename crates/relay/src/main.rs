use std::{
    collections::BTreeSet, env, future::pending, io::stderr, net::SocketAddr, path::PathBuf, time::Duration,
};

use anyhow::{Context, bail, ensure};
use clap::{Args, Parser, Subcommand};
use huxflux_relay::{
    Clock, Door, GRACE, Limits, Names, Relay, SignIn, SignInSettings, Users, serve, serve_strangers,
};
use tokio::{net::TcpListener, select, time::sleep};
use tracing_subscriber::EnvFilter;
use url::Url;

const TIDY_EVERY: Duration = Duration::from_mins(1);
/// For hubs that are away.
const LOOK_EVERY: Duration = Duration::from_secs(30);
const CLIENT_SECRET: &str = "HUXFLUX_RELAY_CLIENT_SECRET";

/// Connects apps with hubs that have no public address. Put it behind something that provides HTTPS.
#[derive(Debug, Parser)]
#[command(name = "huxflux-relay", version, args_conflicts_with_subcommands = true)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
    /// The address to listen on
    #[arg(long, env = "HUXFLUX_RELAY_LISTEN", default_value = "0.0.0.0:8080")]
    listen: SocketAddr,
    /// Without sign-in: the addresses of the hubs that may use it, separated by commas, or `any`
    #[arg(long, env = "HUXFLUX_RELAY_HUBS", value_delimiter = ',')]
    hubs: Vec<String>,
    #[command(flatten)]
    sign_in: SignInArguments,
    /// How many hubs can be connected at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_HUBS", default_value_t = Limits::default().hubs)]
    max_hubs: usize,
    /// How many hubs each person who signed in can have connected at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_HUBS_EACH", default_value_t = Limits::default().hubs_each)]
    max_hubs_each: usize,
    /// How many connections each hub can have at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_CONNECTIONS", default_value_t = Limits::default().connections)]
    max_connections: usize,
    #[command(flatten)]
    outside: OutsideArguments,
    /// After how many minutes without a hub its user's devices are told, if the user wants that. 0 never tells them
    #[arg(long, env = "HUXFLUX_RELAY_AWAY_MINUTES", default_value_t = 10)]
    away_minutes: u64,
    /// Also tell devices through push services in the relay's own network, which hubs can then reach
    #[arg(long, env = "HUXFLUX_RELAY_PUSH_ANYWHERE")]
    push_anywhere: bool,
    /// What to log, such as `debug`
    #[arg(long, env = "HUXFLUX_RELAY_LOG", default_value = "info")]
    log: String,
    /// Where it keeps who is signed in
    #[arg(long, env = "HUXFLUX_RELAY_FILE", default_value = "relay.db", global = true)]
    file: PathBuf,
}

#[derive(Args, Debug)]
struct SignInArguments {
    /// With sign-in: the identity provider, such as `https://accounts.google.com`
    #[arg(long, env = "HUXFLUX_RELAY_ISSUER")]
    issuer: Option<String>,
    /// The relay's client ID at the identity provider. The secret goes into `HUXFLUX_RELAY_CLIENT_SECRET`
    #[arg(long, env = "HUXFLUX_RELAY_CLIENT_ID")]
    client_id: Option<String>,
    /// Where people reach this relay, such as `https://relay.example.com`
    #[arg(long, env = "HUXFLUX_RELAY_URL")]
    url: Option<Url>,
    /// Who may sign in: email addresses and domains, separated by commas, or `any`
    #[arg(long, env = "HUXFLUX_RELAY_USERS")]
    users: Option<Users>,
}

#[derive(Args, Debug)]
struct OutsideArguments {
    /// Gives hubs that want one a web address below this domain, such as `hubs.example.com`
    #[arg(long, env = "HUXFLUX_RELAY_HUB_DOMAIN")]
    hub_domain: Option<Names>,
    /// The address to listen on for these. Nothing in front of it may end HTTPS
    #[arg(long, env = "HUXFLUX_RELAY_HUB_LISTEN", default_value = "0.0.0.0:443")]
    hub_listen: SocketAddr,
    /// Where connections there go that are for any other name, such as `127.0.0.1:8443`
    #[arg(long, env = "HUXFLUX_RELAY_OTHER_NAMES")]
    other_names: Option<String>,
    /// How many connections of strangers each hub can have at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_STRANGERS", default_value_t = Limits::default().visitors)]
    max_strangers: usize,
    /// How many connections to hubs each network address can have at once
    #[arg(long, env = "HUXFLUX_RELAY_MAX_EACH_ADDRESS", default_value_t = Door::default().each_address)]
    max_each_address: usize,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Sign somebody out on all their devices, also while the relay is running
    SignOut { email: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    let filter = EnvFilter::try_new(&arguments.log).context("--log")?;
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(stderr).init();
    if let Some(Command::SignOut { email }) = &arguments.command {
        let ended = SignIn::sign_out(&arguments.file, email).await?;
        tracing::info!("{ended} devices are signed out, within a minute if they are connected");
        return Ok(());
    }
    let (listen, outside) = (arguments.listen, &arguments.outside);
    ensure!(
        outside.hub_domain.is_some() || outside.other_names.is_none(),
        "--other-names needs --hub-domain"
    );
    let door = Door { each_address: outside.max_each_address, others: outside.other_names.clone() };
    let entrance = match &outside.hub_domain {
        Some(_) => {
            let at = outside.hub_listen;
            let entrance = TcpListener::bind(at).await.with_context(|| format!("--hub-listen {at}"))?;
            tracing::info!("web addresses of hubs are at {}", entrance.local_addr()?);
            Some(entrance)
        }
        None => None,
    };
    let relay = relay(arguments).await?;
    let listener = TcpListener::bind(listen).await?;
    tracing::info!("listening on {}", listener.local_addr()?);
    let serving = serve(listener, relay.clone(), stop_requested());
    let too_long = async {
        stop_requested().await;
        sleep(GRACE).await;
    };
    let tidying = async {
        loop {
            if let Err(error) = relay.tidy().await {
                tracing::error!("tidying up failed: {error}");
            }
            sleep(TIDY_EVERY).await;
        }
    };
    let watching = async {
        loop {
            sleep(LOOK_EVERY).await;
            relay.tell_of_absences().await;
        }
    };
    let strangers = async {
        if let Some(entrance) = entrance {
            serve_strangers(entrance, relay.clone(), door).await;
        }
        // The rest decides when the relay has stopped.
        pending::<()>().await;
    };
    select! {
        result = serving => result?,
        () = strangers => {}
        () = too_long => {}
        () = tidying => {}
        () = watching => {}
    }
    Ok(())
}

#[expect(clippy::disallowed_methods, reason = "as an argument, others on the computer could see it")]
fn client_secret() -> anyhow::Result<String> {
    env::var(CLIENT_SECRET).with_context(|| format!("sign-in needs {CLIENT_SECRET}"))
}

/// Whoever forgets to say who may use it gets no relay, and not one for the whole world.
async fn relay(arguments: Arguments) -> anyhow::Result<Relay> {
    let hubs: BTreeSet<String> = arguments.hubs.into_iter().filter(|hub| !hub.is_empty()).collect();
    let limits = Limits {
        hubs: arguments.max_hubs,
        connections: arguments.max_connections,
        hubs_each: arguments.max_hubs_each,
        allowed: None,
        names: arguments.outside.hub_domain,
        visitors: arguments.outside.max_strangers,
        away: Some(Duration::from_mins(arguments.away_minutes)).filter(|away| !away.is_zero()),
        push_anywhere: arguments.push_anywhere,
    };
    let SignInArguments { issuer, client_id, url, users } = arguments.sign_in;
    let Some(issuer) = issuer else {
        ensure!(client_id.is_none() && users.is_none(), "sign-in needs --issuer too");
        return match hubs.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            [] => bail!(
                "say who may use this relay: --issuer and --users for people who sign in, --hubs with \
                 the addresses of your hubs, or --hubs any for everyone"
            ),
            ["any"] => {
                tracing::warn!("anyone can use this relay");
                Ok(Relay::new(limits))
            }
            named => {
                let is_address = |hub: &&str| hub.len() == 64 && hub.bytes().all(|b| b.is_ascii_hexdigit());
                ensure!(
                    named.iter().all(is_address),
                    "--hubs has something that is not the address of a hub"
                );
                Ok(Relay::new(Limits { allowed: Some(hubs), ..limits }))
            }
        };
    };
    ensure!(hubs.is_empty(), "use either --hubs or sign-in, not both");
    let settings = SignInSettings {
        url: url.context("sign-in needs --url")?,
        issuer,
        client_id: client_id.context("sign-in needs --client-id")?,
        client_secret: client_secret()?,
        users: users.context("sign-in needs --users, such as example.com, or any for everyone")?,
        file: arguments.file,
        clock: Clock::default(),
    };
    Ok(Relay::with_sign_in(limits, SignIn::open(settings).await?))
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
