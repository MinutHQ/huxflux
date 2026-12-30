//! Not part of the usual checks: `cargo test -p huxflux-relay --release -- --ignored --nocapture`.

use std::time::{Duration, Instant};

use futures_util::future::try_join_all;
use huxflux_kernel::hash_secret;
use huxflux_tunnel::{Bytes, bytes};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    program::{program, start},
    support::{World, next},
};

const HUBS: usize = 1_000;
const EACH: usize = 3;
const ROUNDS: usize = 20;

/// What the relay keeps in memory, in megabytes.
async fn memory(process: u32) -> u64 {
    let status = tokio::fs::read_to_string(format!("/proc/{process}/status")).await.unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:")).unwrap_or_default();
    line.trim().trim_end_matches(" kB").parse::<u64>().unwrap_or_default() / 1024
}

async fn echo(app: &mut (impl Bytes + ?Sized), hub: &mut (impl Bytes + ?Sized)) -> Duration {
    let (started, mut content) = (Instant::now(), [7; 1024]);
    app.write_all(&content).await.unwrap();
    app.flush().await.unwrap();
    hub.read_exact(&mut content).await.unwrap();
    hub.write_all(&content).await.unwrap();
    hub.flush().await.unwrap();
    app.read_exact(&mut content).await.unwrap();
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, which needs a quiet computer"]
#[expect(clippy::print_stderr, reason = "that is what it is for")]
async fn a_thousand_hubs_and_their_apps() {
    let mut world = World::start().await;
    let mut access = Vec::new();
    for person in 0..HUBS / 50 {
        let session = world.session(&person.to_string(), &format!("{person}@example.com")).await;
        access.push(session.access().await.unwrap());
    }
    // The real program, with the same people.
    let users = [
        "--issuer",
        &world.provider.issuer,
        "--client-id",
        "x",
        "--url",
        "http://127.0.0.1",
        "--users",
        "any",
    ];
    let mut command = program(&users);
    command
        .env("HUXFLUX_RELAY_CLIENT_SECRET", "x")
        .env("HUXFLUX_RELAY_FILE", world.folder.path().join("relay.db"));
    let (relay, url) = start(command).await;
    world.url = url;
    let memory = || memory(relay.id().unwrap());
    let before = memory().await;
    let started = Instant::now();
    let token = |hub: usize| format!("the token of hub number {hub}, long enough");
    let world = &world;
    let access = &access;
    let mut hubs = Vec::new();
    for group in 0..HUBS / 100 {
        let open = (group * 100..(group + 1) * 100).map(|hub| async move {
            world.hub(&token(hub), access.get(hub % access.len()).map(|a| &**a)).await
        });
        hubs.extend(try_join_all(open).await.unwrap());
    }
    eprintln!("{HUBS} hubs in {:?}, {} MB more", started.elapsed(), memory().await - before);
    let (between, started) = (memory().await, Instant::now());
    let mut pairs = Vec::new();
    for (number, hub) in hubs.iter_mut().enumerate() {
        let access = access.get(number % access.len()).map(|a| &**a);
        for _ in 0..EACH {
            let app = world.app(&hash_secret(&token(number)), access).await.unwrap();
            let name = next(hub).await.unwrap();
            pairs.push((bytes(app), bytes(world.app(&format!("../accept/{name}"), None).await.unwrap())));
        }
    }
    let count = pairs.len();
    eprintln!("{count} connections in {:?}, {} MB more", started.elapsed(), memory().await - between);
    let mut times = Vec::new();
    for _ in 0..ROUNDS {
        for (app, hub) in pairs.iter_mut().step_by(10) {
            times.push(echo(app, hub).await);
        }
    }
    times.sort_unstable();
    let at = |share: usize| times.get(times.len() * share / 100).copied().unwrap_or_default();
    eprintln!("there and back, 1 KB: half {:?}, 99 in 100 {:?}", at(50), at(99));

    let started = Instant::now();
    let work = pairs.into_iter().map(|(mut app, mut hub)| {
        tokio::spawn(async move {
            let mut times = Vec::new();
            for _ in 0..ROUNDS {
                times.push(echo(&mut app, &mut hub).await);
            }
            times
        })
    });
    let mut times: Vec<Duration> = try_join_all(work).await.unwrap().into_iter().flatten().collect();
    times.sort_unstable();
    let at = |share: usize| times.get(times.len() * share / 100).copied().unwrap_or_default();
    eprintln!(
        "all {count} at once: {} round trips in {:?}, half {:?}, 99 in 100 {:?}",
        times.len(),
        started.elapsed(),
        at(50),
        at(99)
    );
}
