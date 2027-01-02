use huxflux_protocol::CrashedPart::{Hub, Main};
use tempfile::TempDir;

use crate::support::{NOW, blackbox};

#[test]
fn only_a_process_that_was_never_asked_to_stop_has_crashed() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let begin = |boot| blackbox.begin(Main, boot).unwrap();
    let (running, unfinished) = begin(Some("monday"));
    assert_eq!(unfinished, None, "the first start");
    running.stopping();
    drop(running);
    let (running, unfinished) = begin(Some("monday"));
    assert_eq!(unfinished, None, "it was asked to stop");
    assert!(blackbox.begin(Main, Some("monday")).is_none(), "one that runs hasn't crashed");
    assert_eq!(blackbox.begin(Hub, Some("monday")).unwrap().1, None, "another part");
    // As when it is killed.
    drop(running);
    let (running, unfinished) = begin(Some("monday"));
    assert_eq!(unfinished.unwrap().process, std::process::id());
    drop(running);
    let (running, unfinished) = begin(Some("tuesday"));
    assert_eq!(unfinished, None, "the computer was restarted");
    drop(running);
    assert_eq!(begin(None).1, None, "nobody knows whether the computer was restarted");
}

#[test]
fn this_computer_says_when_it_was_started_and_what_it_is() {
    let boot = huxflux_blackbox::boot().unwrap();
    assert_eq!(huxflux_blackbox::boot().unwrap(), boot);
    let system = huxflux_blackbox::system();
    assert!(system.contains(std::env::consts::ARCH) && system.len() > 12, "{system}");
}

#[test]
fn failed_starts_are_counted_until_one_works() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    for failed in 1..5 {
        assert!(!blackbox.start_failed(NOW).is_to_tell(), "{failed}");
    }
    let starts = blackbox.start_failed(NOW);
    assert!(starts.is_to_tell());
    assert!(blackbox.start_failed(NOW).is_to_tell(), "until the user was told");
    blackbox.told(starts);
    assert!(!blackbox.start_failed(NOW).is_to_tell());
    blackbox.started();
    assert_eq!(blackbox.start_failed(NOW).failed, 1);
}
