//! Not a rule but a number: `cargo nextest run --release -p huxflux-processes --run-ignored only --no-capture`

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use huxflux_processes::{Hidden, Identity, Reader, Root};

use crate::support::{Place, SERVER};

const AGENTS: usize = 200;

/// Each has four commands in the background and a server, in a network of its own if it has limits.
#[tokio::test]
#[ignore = "measures how long it takes, on a computer that does nothing else"]
async fn two_hundred_agents() {
    look_at_them(false).await;
}

#[tokio::test]
#[cfg(target_os = "linux")]
#[ignore = "measures how long it takes, on a computer that does nothing else"]
async fn two_hundred_agents_with_limits() {
    look_at_them(true).await;
}

#[cfg(target_os = "macos")]
fn is_shell(id: Identity, top: Identity) -> bool {
    id == top
}

#[cfg(target_os = "linux")]
fn is_shell(id: Identity, _: Identity) -> bool {
    #[expect(clippy::disallowed_methods, reason = "the system makes this file up in memory")]
    std::fs::read_to_string(format!("/proc/{}/comm", id.pid)).is_ok_and(|name| name.trim() == "sh")
}

async fn look_at_them(limited: bool) {
    let mut place = Place::new();
    let script = "for _ in 1 2 3 4; do sleep 300 & done; python3 -c \"$0\" 127.0.0.1:$1 & wait";
    let limits = ["bwrap", "--unshare-all", "--die-with-parent", "--dev-bind", "/", "/", "--proc", "/proc"];
    let (mut roots, mut kept) = (Vec::new(), Vec::new());
    for number in 0..AGENTS {
        let (who, port) = (format!("agent-{number}"), (20_000 + number).to_string());
        let shell = ["sh", "-c", script, SERVER, &port];
        let words = if limited { [&limits[..], &shell[..]].concat() } else { shell.to_vec() };
        let child = place.start(&who, words[0], &words[1..]);
        let around = if limited { 2 } else { 0 };
        roots.push(Root { around, limited, hidden: Hidden::Program, ..place.root(&who, &child) });
        kept.push(child);
    }
    let servers = |found: &[huxflux_processes::Program]| {
        found.iter().filter(|program| !program.ports.is_empty()).count()
    };
    let began = Instant::now();
    while servers(&place.read(&roots)) < AGENTS {
        let now = place.read(&roots);
        assert!(began.elapsed() < Duration::from_secs(20), "{} of {}", servers(&now), now.len());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // As with agents, whose children are looked at for how they talk with them.
    let agents: Vec<HashSet<_>> = roots
        .iter()
        .map(|root| {
            Reader::below(root.process)
                .unwrap()
                .into_iter()
                .filter(|id| is_shell(*id, root.process))
                .collect()
        })
        .collect();
    for (root, agent) in roots.iter_mut().zip(agents) {
        root.hidden = Hidden::These(agent);
    }
    for _ in 0..3 {
        place.read(&roots);
    }
    let began = Instant::now();
    for _ in 0..20 {
        place.read(&roots);
    }
    let each = began.elapsed() / 20;
    #[expect(clippy::print_stderr, reason = "the point of it")]
    {
        eprintln!("limited: {limited}, one look: {each:?}");
    }
    assert!(each < Duration::from_millis(200));
    // Each as one program, which ends sooner.
    for root in &mut roots {
        root.hidden = Hidden::Program;
    }
    let stops = place
        .read(&roots)
        .into_iter()
        .map(|program| tokio::spawn(huxflux_processes::stop(program.top, Duration::ZERO)));
    for stop in stops.collect::<Vec<_>>() {
        stop.await.unwrap().unwrap();
    }
}
