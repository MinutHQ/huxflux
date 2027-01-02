//! Starts a hub with made-up work, for people who build apps. Its agents are scripted, so nobody needs an account.

#![expect(
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::print_stdout,
    reason = "a program for developers may wait for the disk, print, and stop at a mistake in the story"
)]

mod example_away;
mod example_captures;
mod example_clean;
mod example_events;
mod example_hosts;
mod example_hub;
mod example_link;
mod example_parts;
mod example_play;
mod example_pulls;
mod example_recording;
mod example_repositories;
mod example_saved;
mod example_story;
mod example_updates;
mod example_words;

use std::{net::SocketAddr, path::PathBuf};

use clap::Parser;
use example_play::Play;
use huxflux_hux::{INSIDE, run_inside};
use huxflux_testkit::fake_agent::run_if_asked_with;

/// A hub with made-up work and scripted agents, to build apps with.
#[derive(Parser)]
struct Arguments {
    /// Where the hub listens.
    #[arg(long, default_value = "127.0.0.1:4700")]
    listen: SocketAddr,
    /// Also starts a relay, and prints an address that reaches the hub through it, as a phone away from home does.
    #[arg(long, conflicts_with = "record")]
    away: bool,
    /// Starts at once, without the made-up day.
    #[arg(long, conflicts_with = "record")]
    empty: bool,
    /// Offers an update that works, and after that one that goes back. Each download takes this many seconds.
    #[arg(
        long, conflicts_with = "record", value_name = "SECONDS", num_args = 0..=1, require_equals = true,
        default_missing_value = "5"
    )]
    updates: Option<u64>,
    /// Writes the example data to this folder instead, and ends.
    #[arg(long)]
    record: Option<PathBuf>,
    /// With `--record`: takes seconds instead of a minute, and fails if the hub does something else than the last time.
    #[arg(long, requires = "record")]
    as_before: bool,
}

impl From<Arguments> for Play {
    fn from(Arguments { listen, away, empty, updates, .. }: Arguments) -> Self {
        Self { listen, away, empty, updates }
    }
}

fn main() -> anyhow::Result<()> {
    // The machine starts this same program for each agent, and around those that have limits.
    if let Ok(plan) = std::env::var(INSIDE) {
        std::process::exit(run_inside(&plan)?.into());
    }
    run_if_asked_with(Some(example_words::steps));
    let arguments = Arguments::parse();
    let Some(folder) = example_clean::folder()? else { return example_clean::start_again() };
    tracing_subscriber::fmt().with_env_filter("warn").with_writer(std::io::stderr).init();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async {
        match &arguments.record {
            Some(to) => example_play::record(&folder, to, arguments.as_before).await,
            None => example_play::play(&folder, arguments.into()).await,
        }
    })
}
