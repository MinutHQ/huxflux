//! Programs with limits, which have a network and a view of processes of their own.

use std::time::Duration;

use huxflux_processes::{Reach, Root};

use crate::support::{Place, numbers};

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
