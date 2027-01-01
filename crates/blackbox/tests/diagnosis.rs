use std::path::Path;

use huxflux_blackbox::{Diagnosis, Hide, last_lines};
use huxflux_protocol::CrashedPart::Hub;
use tempfile::TempDir;

use crate::support::{NOW, blackbox, crash};

#[test]
fn one_file_says_what_is_known_and_nothing_secret() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let reports = [blackbox.report(crash(Hub, NOW), &[])];
    let log = vec!["token=abc in /home/annalena".into(), "the end".into()];
    let diagnosis = Diagnosis { about: &blackbox.about, now_ms: NOW, reports: &reports, log };
    let text = diagnosis.text(&Hide::new(Some(Path::new("/home/annalena")), &[]));
    for expected in [
        "sent to nobody",
        "Version: 1.2.3",
        "Made: 2026-01-01T12:00:00Z",
        "the hub ended with code 1",
        "token=[removed] in ~\nthe end",
    ] {
        assert!(text.contains(expected), "{expected} is missing:\n{text}");
    }
    assert!(!text.contains("annalena"));
}

#[test]
fn only_whole_lines_of_a_long_log_are_read() {
    let home = TempDir::new().unwrap();
    let log = home.path().join("x.log");
    assert_eq!(last_lines(&log), (vec![], None));
    std::fs::write(&log, "first\nsecond").unwrap();
    assert_eq!(last_lines(&log).0, ["first", "second"]);
    std::fs::write(&log, format!("{}\nlast\n", "x".repeat(300 * 1024))).unwrap();
    let (lines, changed) = last_lines(&log);
    assert_eq!(lines, ["last"]);
    assert!(changed.is_some());
}
