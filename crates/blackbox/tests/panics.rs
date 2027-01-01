//! A real process that panics.

use std::{env::current_exe, process::Command};

use huxflux_blackbox::{Crash, end_of, is_crash, watch_panics};
use huxflux_protocol::CrashedPart::Hub;
use jiff::Timestamp;
use tempfile::TempDir;

use crate::support::{blackbox, crash};

const HOME: &str = "BLACKBOX_TEST_HOME";

/// Runs only as the process of the test below.
#[test]
#[ignore = "another test starts it"]
fn panics() {
    let Some(home) = std::env::var_os(HOME) else { return };
    watch_panics(blackbox(home.as_ref()));
    let token = "planted-words";
    panic!("no {token} in /home/annalena/x");
}

#[test]
fn a_panic_is_in_the_report_with_its_place() {
    let home = TempDir::new().unwrap();
    let mut command = Command::new(current_exe().unwrap());
    command.args(["--exact", "panics::panics", "--ignored"]).env(HOME, home.path());
    let child = command.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn();
    let child = child.unwrap();
    let process = child.id();
    let output = child.wait_with_output().unwrap();
    assert!(is_crash(output.status));
    let blackbox = blackbox(home.path());
    let now = Timestamp::now().as_millisecond();
    let ended = || Crash { ended: end_of(output.status), process: Some(process), ..crash(Hub, now) };
    let report = blackbox.report(ended(), &["planted-words".into()]);
    let panic = report.panic.unwrap();
    assert_eq!(panic.message, "no [removed] in ~/x");
    assert!(panic.place.starts_with("crates/blackbox/tests/panics.rs:"), "{}", panic.place);
    assert_eq!(report.ended.code, Some(101));
    assert_eq!(blackbox.report(ended(), &[]).panic, None, "it belongs to one process");
}

#[test]
fn a_panic_long_before_the_end_is_not_why_it_ended() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    for (later, expected) in [(1000, true), (60_000, false)] {
        std::fs::create_dir_all(home.path().join("crashes")).unwrap();
        let note = r#"{"message":"a","place":"b","at_ms":1000}"#;
        std::fs::write(home.path().join("crashes/panic-7.json"), note).unwrap();
        let report = blackbox.report(Crash { process: Some(7), ..crash(Hub, 1000 + later) }, &[]);
        assert_eq!(report.panic.is_some(), expected, "{later}");
    }
}
