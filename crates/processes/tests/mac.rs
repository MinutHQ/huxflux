//! Without views of processes of their own, as Linux has them, what was cut loose has to be remembered.

use std::time::Duration;

use huxflux_processes::{Hidden, Program, Reader, Root, stop};

use crate::support::{Place, id, until_ended};

/// The system can hide the variables of its own programs, and then their mark can't be read.
#[tokio::test]
async fn a_program_of_the_system_is_found_by_who_started_it() {
    let mut place = Place::new();
    let shell = place.start("a", "/bin/sh", &["-c", "/bin/sleep 300 & wait"]);
    let roots = [place.root("a", &shell)];
    let found = place.until(&roots, |found| found.len() == 1 && found[0].members.len() == 2).await;
    stop(found[0].top, Duration::ZERO).await.unwrap();
}

#[tokio::test]
async fn what_was_seen_once_stays_known_after_it_was_cut_loose() {
    let mut place = Place::new();
    let code = "import os; os.fork() and (time.sleep(1), os._exit(0)); os.setsid(); os.execl('/bin/sleep', 'sleep', '300')";
    let mut agent = place.serve("a", "", code);
    let roots = [Root { hidden: Hidden::Program, ..place.root("a", &agent) }];
    let found = place.until(&roots, |found| found.len() == 1).await;
    agent.wait().await.unwrap();
    let left = place.read(&roots);
    assert_eq!((left[0].top, &left[0].mark, left[0].root), (found[0].top, &found[0].mark, None));
    assert!(stop(left[0].top, Duration::from_secs(5)).await.unwrap());
}

/// As with `(sleep 300 &)` in a terminal, which ends its parent before anybody can look.
#[tokio::test]
async fn what_stays_in_a_terminal_belongs_to_its_shell() {
    let mut place = Place::new();
    let code = "import subprocess; os.setsid(); subprocess.run(['/bin/sh', '-c', '(/bin/sleep 300 &)'])";
    let shell = place.serve("a", "", code);
    let roots = [Root { hidden: Hidden::Program, ..place.root("a", &shell) }];
    // The shell in between shows up too if somebody looks early enough.
    let is_alone = |found: &[Program]| {
        found.len() == 1
            && Reader::default().describe(&found[0]).is_some_and(|one| one.command == "/bin/sleep 300")
    };
    let found = place.until(&roots, is_alone).await;
    assert!(stop(roots[0].process, Duration::ZERO).await.unwrap());
    until_ended(found[0].top).await;
    assert_eq!(roots[0].process.pid, id(&shell));
}
