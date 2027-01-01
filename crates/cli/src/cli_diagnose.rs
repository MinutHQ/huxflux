//! Writes the file with what is known about problems on this computer. Works when nothing else does.

use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::Context;
use huxflux_blackbox::{About, Blackbox, Diagnosis, Hide, last_lines};
use huxflux_protocol::CrashedPart;
use jiff::Timestamp;

use crate::cli_crashes::log_of;

/// Returns what to tell the user.
pub(crate) fn diagnose(home: &Path, to: Option<PathBuf>) -> anyhow::Result<String> {
    let blackbox = Blackbox::new(home, About::here(huxflux_releases::running_text()));
    let reports = blackbox.reports();
    let mut log = Vec::new();
    for part in [CrashedPart::Hub, CrashedPart::Runner, CrashedPart::Main] {
        log.extend(last_lines(&log_of(home, part)).0);
    }
    let lines = log.len();
    let hide = Hide::new(blackbox.about.user_home.as_deref(), &[]);
    let now_ms = Timestamp::now().as_millisecond();
    let text = Diagnosis { about: &blackbox.about, now_ms, reports: &reports, log }.text(&hide);
    let path = std::path::absolute(to.unwrap_or_else(|| "huxflux-diagnostics.txt".into()))?;
    write(&path, &text).with_context(|| format!("write {}", path.display()))?;
    let end = if lines == 0 { "No log was found." } else { "It also has the end of the log." };
    Ok(format!(
        "Saved {}\n\nIt has the version, the system, the name of this computer and {} about crashes here. {end}\n\
         Passwords, keys and the name of your home folder were taken out as far as Huxflux recognizes them.\n\
         Nothing was sent to anyone. Read the file before you give it to someone.",
        path.display(),
        match reports.len() {
            0 => "no reports".to_owned(),
            1 => "1 report".into(),
            many => format!("{many} reports"),
        },
    ))
}

/// Only for this user.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}
