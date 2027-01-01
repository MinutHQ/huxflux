use std::time::Duration;

use huxflux_processes::stop;
use tokio::time::Instant;

use crate::support::{Place, SOON};

#[tokio::test]
async fn a_program_ends_with_all_that_it_started_and_nothing_else() {
    let mut place = Place::new();
    let shell = place.start("a", "sh", &["-c", "sh -c 'sleep 298 & sleep 299 & wait' & wait"]);
    let other = place.start("b", "sleep", &["297"]);
    let roots = [place.root("a", &shell), place.root("b", &other)];
    let found = place.until(&roots, |found| found.len() == 2 && found[0].members.len() == 4).await;
    let began = Instant::now();
    assert!(stop(found[0].top, SOON).await.unwrap());
    assert!(began.elapsed() < SOON, "all of them ended when they were asked");
    assert_eq!(place.read(&roots), found[1..]);
}

#[tokio::test]
async fn who_does_not_listen_is_ended_by_force() {
    let mut place = Place::new();
    let _stubborn = place.serve("a", "", "import signal; signal.signal(15, signal.SIG_IGN); os.fork()");
    let found = place.until(&[], |found| found.len() == 1 && found[0].members.len() == 2).await;
    assert!(stop(found[0].top, Duration::from_millis(200)).await.unwrap());
    assert_eq!(place.read(&[]), []);
}

#[tokio::test]
async fn it_gets_the_time_to_clean_up() {
    let mut place = Place::new();
    let folder = tempfile::TempDir::new().unwrap();
    let file = folder.path().join("done");
    let code = format!(
        "import signal; signal.signal(15, lambda *_: (time.sleep(0.3), open({:?}, 'w').close(), os._exit(0)))",
        file.to_str().unwrap()
    );
    let _server =
        place.serve("a", "", &format!("{code}; open({:?}, 'w').close()", folder.path().join("ready")));
    while !folder.path().join("ready").exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let found = place.read(&[]);
    assert!(stop(found[0].top, SOON).await.unwrap() && file.exists());
}

#[tokio::test]
async fn a_paused_program_can_be_stopped() {
    let mut place = Place::new();
    let paused = place.start("a", "sh", &["-c", "kill -STOP $$"]);
    let roots = [place.root("a", &paused)];
    let found = place.until(&roots, |found| found.len() == 1).await;
    assert!(stop(found[0].top, SOON).await.unwrap());
}
