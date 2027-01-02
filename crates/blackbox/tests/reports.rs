use std::os::unix::fs::PermissionsExt;

use huxflux_blackbox::Crash;
use huxflux_kernel::CrashId;
use huxflux_protocol::CrashedPart::{Hub, Plugin, Runner};
use tempfile::TempDir;

use crate::support::{NOW, blackbox, crash};

const HOUR: i64 = 60 * 60 * 1000;

#[test]
fn a_report_says_what_is_known_without_secrets() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let mut log: Vec<_> = (0..150).map(|number| format!("line {number}")).collect();
    log.push("opened /home/annalena/x with planted-words and password=abc".into());
    let report = blackbox.report(Crash { log, ..crash(Hub, NOW) }, &["planted-words".into()]);
    blackbox.save(&report).unwrap();
    assert_eq!(blackbox.reports(), std::slice::from_ref(&report));
    assert_eq!((report.part, report.at_ms, report.lately), (Hub, NOW, 1));
    assert_eq!((report.computer.as_str(), report.version.as_str()), ("desk", "1.2.3"));
    assert_eq!((report.log.len(), report.log[0].as_str()), (100, "line 51"));
    assert_eq!(report.log[99], "opened ~/x with [removed] and password=[removed]");

    let folder = home.path().join("crashes");
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    for file in std::fs::read_dir(&folder).unwrap() {
        assert_eq!(mode(&file.unwrap().path()), 0o600);
    }
    blackbox.remove(report.id).unwrap();
    blackbox.remove(report.id).unwrap();
    assert_eq!(blackbox.reports(), []);
}

#[test]
fn one_part_that_crashes_all_the_time_leaves_room_for_the_others() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let save = |part, at_ms| {
        let report = blackbox.report(crash(part, at_ms), &[]);
        blackbox.save(&report).unwrap();
        report
    };
    let runner = save(Runner, NOW);
    let hubs: Vec<_> = (0..40).map(|number| save(Hub, NOW + number * 1000)).collect();
    assert_eq!(hubs[39].lately, 40);
    let kept: Vec<_> = blackbox.reports().into_iter().map(|report| report.id).collect();
    let expected = [&hubs[39], &hubs[3], &hubs[2], &hubs[1], &hubs[0], &runner].map(|report| report.id);
    assert_eq!(kept, expected, "how it began, and how it is now");

    for number in 1..40 {
        save(Runner, NOW + number * 2 * HOUR);
    }
    assert_eq!(blackbox.reports().len(), 30);
}

#[test]
fn how_often_lately_is_counted_for_each_part_and_plugin() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let lately = |plugin: Option<&str>, at_ms| {
        let part = if plugin.is_some() { Plugin } else { Hub };
        let crash = Crash { plugin: plugin.map(Into::into), ..crash(part, at_ms) };
        blackbox.report(crash, &[]).lately
    };
    assert_eq!((lately(None, NOW), lately(None, NOW + HOUR)), (1, 2));
    assert_eq!((lately(Some("a"), NOW), lately(Some("b"), NOW), lately(Some("a"), NOW)), (1, 1, 2));
    assert_eq!(lately(None, NOW + 24 * HOUR), 2, "the first was a day ago");
}

#[test]
fn a_crash_is_still_reported_when_nothing_can_be_saved() {
    let home = TempDir::new().unwrap();
    // A file is where the folder should be.
    std::fs::write(home.path().join("crashes"), "").unwrap();
    let blackbox = blackbox(home.path());
    let report = blackbox.report(crash(Hub, NOW), &[]);
    assert_eq!(report.lately, 1);
    assert!(blackbox.save(&report).is_err());
    assert_eq!(blackbox.reports(), []);
}

#[test]
fn a_damaged_or_foreign_file_is_left_out() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let report = blackbox.report(crash(Hub, NOW), &[]);
    blackbox.save(&report).unwrap();
    let folder = home.path().join("crashes");
    std::fs::write(folder.join(format!("{}.json", CrashId::generate())), "{").unwrap();
    std::fs::write(folder.join("notes.json"), "{}").unwrap();
    assert_eq!(blackbox.reports(), [report]);
}

#[test]
fn a_key_that_begins_before_the_lines_that_are_kept_is_gone_too() {
    let home = TempDir::new().unwrap();
    let mut log = vec!["-----BEGIN PRIVATE KEY-----".to_owned()];
    log.extend((0..200).map(|number| format!("planted {number}")));
    log.extend(["-----END PRIVATE KEY-----".into(), "after it".into()]);
    log.extend((0..199).map(|number| format!("line {number}")));
    let report = blackbox(home.path()).report(Crash { log, ..crash(Hub, NOW) }, &[]);
    assert!(!report.log.iter().any(|line| line.contains("planted")), "{:?}", report.log);
    assert_eq!(report.log.last().unwrap(), "line 198");

    let mut log = vec!["-----BEGIN PRIVATE KEY-----".to_owned()];
    log.extend((0..150).map(|number| format!("planted {number}")));
    let report = blackbox(home.path()).report(Crash { log, ..crash(Hub, NOW) }, &[]);
    assert_eq!(report.log, ["[removed]"]);
}

#[test]
fn each_report_is_given_to_the_hub_once() {
    let home = TempDir::new().unwrap();
    let blackbox = blackbox(home.path());
    let save = || {
        let report = blackbox.report(crash(Runner, NOW), &[]);
        blackbox.save(&report).unwrap();
        report
    };
    blackbox.save(&blackbox.report(crash(Hub, NOW), &[])).unwrap();
    let (first, second) = (save(), save());
    assert_eq!(blackbox.unreported(), [first.clone(), second.clone()]);
    blackbox.reported(first.id).unwrap();
    assert_eq!(blackbox.unreported(), std::slice::from_ref(&second));
    blackbox.reported(second.id).unwrap();
    let third = save();
    assert_eq!(blackbox.unreported(), [third]);
}
