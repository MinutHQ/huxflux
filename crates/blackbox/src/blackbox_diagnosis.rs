//! One file that says what is known about a computer's problems, for whoever the user wants to give it to.
#![expect(clippy::disallowed_methods, reason = "small files, read where it may block")]

use std::{
    fmt::Write,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use huxflux_protocol::{CrashReport, CrashedPart};
use jiff::Timestamp;

use crate::{blackbox_folder::About, blackbox_hide::Hide, blackbox_running::changed_at_ms};

const LINES: usize = 300;
/// Of a log, enough for those lines.
const END: u64 = 256 * 1024;

pub struct Diagnosis<'a> {
    pub about: &'a About,
    pub now_ms: i64,
    /// The newest first.
    pub reports: &'a [CrashReport],
    pub log: Vec<String>,
}

impl Diagnosis<'_> {
    /// Plain text, so that the user can read it before giving it to someone.
    pub fn text(&self, hide: &Hide) -> String {
        let Self { about, now_ms, reports, log } = self;
        let mut text = format!(
            "Huxflux diagnostics\n\n\
             This file was made on your computer and was sent to nobody. Passwords, keys and the name of your home \
             folder were taken out. Names of computers and plugins, and lines of the log, are in it. Read it before \
             you give it to someone.\n\n\
             Made: {}\nComputer: {}\nVersion: {}\nSystem: {}\n\nCrashes: {}\n",
            time(*now_ms),
            about.computer,
            about.version,
            about.system,
            reports.len(),
        );
        for report in *reports {
            describe(&mut text, report);
        }
        let first = log.len().saturating_sub(LINES);
        let log: Vec<_> = hide.lines(log).into_iter().skip(first).collect();
        // Writing to a text can't fail.
        write!(text, "\nLast {} lines of the log\n\n{}\n", log.len(), log.join("\n")).ok();
        text
    }
}

fn describe(text: &mut String, report: &CrashReport) {
    let part = match (report.part, &report.plugin) {
        (CrashedPart::Hub, _) => "hub".to_owned(),
        (CrashedPart::Runner, _) => "runner".into(),
        (CrashedPart::Main, _) => "main process".into(),
        (CrashedPart::Plugin, name) => format!("plugin {}", name.as_deref().unwrap_or_default()),
    };
    let mut lines = vec![
        format!("\n{} {}: the {part} {}", time(report.at_ms), report.id, report.ended.text),
        format!("  on {}, {}, version {}", report.computer, report.system, report.version),
        format!("  {} in the 24 hours before", report.lately),
    ];
    if let Some(panic) = &report.panic {
        lines.push(format!("  panic at {}: {}", panic.place, panic.message));
    }
    lines.extend(report.log.iter().map(|line| format!("  | {line}")));
    text.push_str(&lines.join("\n"));
    text.push('\n');
}

fn time(ms: i64) -> String {
    Timestamp::from_millisecond(ms).map(|time| time.to_string()).unwrap_or_default()
}

/// The end of a log, and when something was last written to it. Nothing if it can't be read.
pub fn last_lines(log: &Path) -> (Vec<String>, Option<i64>) {
    let read = || {
        let mut file = File::open(log).ok()?;
        let size = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(END))).ok()?;
        let mut bytes = Vec::new();
        file.take(END).read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        // The first one is cut, and half a secret isn't recognized.
        let lines = text.lines().skip(usize::from(size > END));
        Some(lines.map(ToOwned::to_owned).collect())
    };
    (read().unwrap_or_default(), changed_at_ms(log))
}
