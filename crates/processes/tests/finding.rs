use std::time::Duration;

use huxflux_processes::{Hidden, Reach, Root};
use huxflux_testkit::Port;

use crate::support::{Place, id, numbers, until_ended};

#[tokio::test]
async fn a_server_appears_with_its_ports_and_disappears_with_them() {
    let mut place = Place::new();
    let held = [(); 3].map(|()| Port::hold());
    let [local, open, six] = held.each_ref().map(|held| held.address.port());
    // Not every computer has the newer kind.
    let new_kind = if std::net::TcpListener::bind("[::1]:0").is_ok() { "::1" } else { "127.0.0.1" };
    let mut server = place.serve("a", &format!("127.0.0.1:{local},0.0.0.0:{open},{new_kind}:{six}"), "");
    let found = place.until(&[], |found| found.len() == 1 && found[0].ports.len() == 3).await;
    let port = |number, reach| huxflux_processes::Port { number, reach };
    let mut expected =
        [port(local, Reach::ThisComputer), port(open, Reach::Network), port(six, Reach::ThisComputer)];
    expected.sort();
    assert_eq!(found[0].ports, expected);
    assert_eq!((found[0].top.pid, &*found[0].mark), (id(&server), place.mark("a").as_str()));
    assert!(found[0].memory > 100_000, "{found:?}");
    server.kill().await.unwrap();
    assert_eq!(place.read(&[]), []);
}

#[tokio::test]
async fn a_port_that_opens_and_closes_later_is_noticed() {
    let mut place = Place::new();
    let held = Port::hold();
    let port = held.address.port();
    let code = format!(
        "time.sleep(0.3); kept = [listen('127.0.0.1:{port}')]; time.sleep(0.5); kept[0].close(); kept = []"
    );
    let _server = place.serve("a", "", &code);
    place.until(&[], |found| found.len() == 1 && found[0].ports.is_empty()).await;
    place.until(&[], |found| numbers(&found[0]) == [port]).await;
    place.until(&[], |found| found[0].ports.is_empty()).await;
}

#[tokio::test]
async fn several_processes_can_share_a_port() {
    let mut place = Place::new();
    let held = Port::hold();
    let port = held.address.port();
    let code = "[os.fork() or time.sleep(300) for _ in range(3)]; time.sleep(0.4); os._exit(0)";
    let server = place.serve("a", &format!("127.0.0.1:{port}"), code);
    let found = place.until(&[], |found| found.len() == 1 && found[0].members.len() == 4).await;
    assert_eq!(numbers(&found[0]), [port]);
    let first = found[0].top;
    drop(server);
    until_ended(first).await;
    // Each is one of its own now, and all still accept connections.
    let found = place.until(&[], |found| found.len() == 3).await;
    assert!(found.iter().all(|program| numbers(program) == [port]), "{found:?}");
    for program in found {
        huxflux_processes::stop(program.top, Duration::ZERO).await.unwrap();
    }
}

#[tokio::test]
async fn a_port_belongs_to_who_has_it_now() {
    let mut place = Place::new();
    let held = Port::hold();
    let port = held.address.port();
    let address = format!("127.0.0.1:{port}");
    let mut first = place.serve("a", &address, "");
    let mut second = place.serve("b", "", "");
    let who = |found: &[huxflux_processes::Program]| {
        found.iter().find(|program| !program.ports.is_empty()).map(|program| program.mark.to_string())
    };
    let (a, b) = (place.mark("a"), place.mark("b"));
    place.until(&[], |found| who(found) == Some(a.clone())).await;
    first.kill().await.unwrap();
    second.kill().await.unwrap();
    let _second = place.serve("b", &address, "");
    place.until(&[], |found| who(found) == Some(b.clone())).await;
}

#[tokio::test]
async fn a_program_that_was_seen_before_it_had_its_mark_is_found() {
    let mut place = Place::new();
    let mut shell = tokio::process::Command::new("sh");
    let code = format!("read go; {}='{}' exec sleep 300", huxflux_processes::MARK, place.mark("a"));
    let mut child =
        shell.args(["-c", &code]).stdin(std::process::Stdio::piped()).kill_on_drop(true).spawn().unwrap();
    assert_eq!(place.read(&[]), []);
    // The same process becomes another program, like everything that is started.
    drop(child.stdin.take());
    let found = place.until(&[], |found| !found.is_empty()).await;
    assert_eq!((found[0].top.pid, &*found[0].mark), (id(&child), place.mark("a").as_str()));
}

#[tokio::test]
async fn what_was_cut_loose_is_found_by_its_mark() {
    let mut place = Place::new();
    let held = Port::hold();
    let port = held.address.port();
    let script = format!("setsid python3 -c \"$0\" 127.0.0.1:{port} & sleep 0.1");
    let mut shell = place.start("a", "sh", &["-c", &script, crate::support::SERVER]);
    let root = place.root("a", &shell);
    shell.wait().await.unwrap();
    let found =
        place.until(std::slice::from_ref(&root), |found| found.iter().any(|one| !one.ports.is_empty())).await;
    assert_eq!((found.len(), numbers(&found[0]), found[0].root), (1, vec![port], None));
    huxflux_processes::stop(found[0].top, Duration::from_secs(5)).await.unwrap();
}

#[tokio::test]
async fn the_family_counts_without_a_mark_too_and_others_never() {
    let mut place = Place::new();
    let held = Port::hold();
    let port = held.address.port();
    let script = format!("env -i PATH=\"$PATH\" python3 -c \"$0\" 127.0.0.1:{port} & wait");
    let shell = place.start("a", "sh", &["-c", &script, crate::support::SERVER]);
    let root = Root { hidden: Hidden::Program, ..place.root("a", &shell) };
    let found = place.until(&[root], |found| found.iter().any(|one| !one.ports.is_empty())).await;
    assert_eq!((found.len(), numbers(&found[0])), (1, vec![port]));

    // The same computer has other programs, also of another Huxflux.
    let mut stranger = Place::new();
    stranger.reader = huxflux_processes::Reader::new("someone-else/");
    assert_eq!(stranger.read(&[]), []);
    huxflux_processes::stop(found[0].top, Duration::ZERO).await.unwrap();
}

#[tokio::test]
async fn a_program_is_described_as_it_is_now() {
    let mut place = Place::new();
    let _server = place.start("a", "sh", &["-c", "sleep 299 & wait"]);
    let found = place.until(&[], |found| found.len() == 1 && found[0].members.len() == 2).await;
    let described = place.reader.describe(&found[0]).unwrap();
    assert_eq!((described.name.as_str(), described.command.as_str()), ("sleep 299", "sleep 299"));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let age = i64::try_from(now).unwrap() - described.started_at_ms;
    assert!((-100..20_000).contains(&age), "{age}");
    huxflux_processes::stop(found[0].top, Duration::ZERO).await.unwrap();
}

/// The same port in each, with a network of its own.
#[tokio::test]
async fn programs_in_their_own_networks_are_told_apart() {
    let mut place = Place::new();
    let mut roots = Vec::new();
    let mut kept = Vec::new();
    for who in ["a", "b"] {
        let limits = ["--unshare-all", "--die-with-parent", "--ro-bind", "/", "/", "--proc", "/proc", "--"];
        let run =
            ["python3", "-c", crate::support::SERVER, "127.0.0.1:3000,0.0.0.0:3001", "os.environ.clear()"];
        // The second one says that it is the first one.
        let child = place.start("a", "bwrap", &[&limits[..], &run[..]].concat());
        roots.push(Root {
            around: 2,
            limited: true,
            mark: place.mark(who).into(),
            ..place.root("a", &child)
        });
        kept.push(child);
    }
    let found =
        place.until(&roots, |found| found.len() == 2 && found.iter().all(|one| one.ports.len() == 2)).await;
    let mut marks: Vec<_> = found.iter().map(|program| program.mark.to_string()).collect();
    marks.sort();
    assert_eq!(marks, [place.mark("a"), place.mark("b")]);
    let closed = [3000, 3001].map(|number| huxflux_processes::Port { number, reach: Reach::Closed });
    assert!(found.iter().all(|program| program.ports == closed), "{found:?}");
    assert!(huxflux_processes::stop(found[0].top, Duration::from_secs(5)).await.unwrap());
    place.until(&roots, |now| now.len() == 1 && now[0].mark == found[1].mark).await;
}

/// Its sockets are the same before and after, which is when the system is asked less often.
#[tokio::test]
async fn a_server_with_limits_that_begins_to_listen_late_is_noticed() {
    let mut place = Place::new();
    let code = "one = socket.socket(); one.bind(('127.0.0.1', 3000)); time.sleep(1); one.listen()";
    let limits = ["--unshare-all", "--die-with-parent", "--ro-bind", "/", "/", "--proc", "/proc", "--"];
    let run = ["python3", "-c", crate::support::SERVER, "", code];
    let child = place.start("a", "bwrap", &[&limits[..], &run[..]].concat());
    let roots = [Root { around: 2, limited: true, ..place.root("a", &child) }];
    place.until(&roots, |found| found.len() == 1 && found[0].ports.is_empty()).await;
    place.until(&roots, |found| found.len() == 1 && numbers(&found[0]) == [3000]).await;
}

/// Node gives a program sockets, and most others give it pipes.
#[tokio::test]
async fn helpers_that_an_agent_starts_later_are_told_apart_from_its_commands() {
    let code = "
import subprocess
null, pipe = subprocess.DEVNULL, subprocess.PIPE
kept, far = socket.socketpair()
def run(seconds, stdin, stdout): kept_too.append(subprocess.Popen(['sleep', str(seconds)], stdin=stdin, stdout=stdout))
kept_too = []
time.sleep(0.5)
run(3001, far, far)
run(3002, pipe, pipe)
run(3003, null, pipe)
run(3004, pipe, null)
kept_too.append(subprocess.Popen(['sh', '-c', 'cat | sleep 3005; true'], stdin=null, stdout=pipe))
kept_too.append(subprocess.Popen(['sh', '-c', 'sleep 3006; true'], stdin=pipe, stdout=pipe))
kept_too.append(subprocess.Popen(['sh', '-c', 'sleep 3007 | sleep 3008; true'], stdin=pipe, stdout=pipe))
";
    let mut place = Place::new();
    let agent = place.serve("a", "", code);
    let root = place.root("a", &agent);
    let ready = Hidden::These([root.process].into());
    let roots = [Root { hidden: ready, ..root }];
    let names = |place: &mut Place, found: &[huxflux_processes::Program]| {
        let mut names: Vec<_> =
            found.iter().filter_map(|one| Some(place.reader.describe(one)?.command)).collect();
        names.sort();
        names
    };
    // The last two are like shells that are kept open. A pipe between two commands doesn't lead to the agent.
    let expected = ["sleep 3003", "sleep 3004", "sleep 3005", "sleep 3007", "sleep 3008"];
    let end = std::time::Instant::now() + crate::support::SOON;
    loop {
        let found = place.read(&roots);
        let names = names(&mut place, &found);
        if names == expected {
            break;
        }
        assert!(std::time::Instant::now() < end, "{names:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for id in huxflux_processes::Reader::below(roots[0].process).unwrap() {
        huxflux_processes::stop(id, Duration::ZERO).await.unwrap();
    }
}
