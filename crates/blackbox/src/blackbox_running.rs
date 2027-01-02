//! Finds out at the next start that a process without a parent ended unexpectedly.
#![expect(clippy::disallowed_methods, reason = "small files, read where it may block")]

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::Path,
    process::Command,
    time::UNIX_EPOCH,
};

use huxflux_protocol::CrashedPart;
use serde::{Deserialize, Serialize};

use crate::blackbox_folder::Blackbox;

/// Says that a process runs. It is deleted when the process is asked to stop.
#[derive(Debug, Serialize, Deserialize)]
struct Mark {
    process: u32,
    /// Another one means that the computer was restarted, so that nothing crashed.
    boot: String,
}

/// Keep it as long as the process runs. Dropping it leaves the mark, as a crash does.
#[derive(Debug)]
pub struct Running {
    blackbox: Blackbox,
    name: String,
    /// Locked, so that a second one that starts meanwhile doesn't take it for a crash.
    _file: File,
}

/// What an earlier process left behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub process: u32,
}

impl Blackbox {
    /// Marks that this process runs, and says whether the one before it was never asked to stop. `boot` tells one
    /// start of the computer from the next. `None` if another one runs already.
    pub fn begin(&self, part: CrashedPart, boot: Option<&str>) -> Option<(Running, Option<Unfinished>)> {
        self.make_folder().ok()?;
        let name = format!("running-{}.json", serde_json::to_value(part).ok()?.as_str()?);
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(self.folder.join(&name)).ok()?;
        file.try_lock().ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        let earlier = serde_json::from_str::<Mark>(&text).ok();
        // Without knowing that the computer wasn't restarted, nobody is told something wrong.
        let unfinished = earlier
            .filter(|mark| boot.is_some_and(|boot| boot == mark.boot))
            .map(|mark| Unfinished { process: mark.process });
        let mark = Mark { process: std::process::id(), boot: boot.unwrap_or_default().into() };
        file.set_len(0).ok()?;
        file.rewind().ok()?;
        file.write_all(&serde_json::to_vec(&mark).ok()?).ok()?;
        Some((Running { blackbox: self.clone(), name, _file: file }, unfinished))
    }
}

impl Running {
    /// Call it as soon as the process is asked to stop. Whatever ends it after that is no crash.
    pub fn stopping(&self) {
        self.blackbox.delete(&self.name).ok();
    }
}

/// Changes with each start of the computer.
pub fn boot() -> Option<String> {
    let text = if cfg!(target_os = "macos") {
        let output = Command::new("/usr/sbin/sysctl").args(["-n", "kern.bootsessionuuid"]).output().ok()?;
        String::from_utf8(output.stdout).ok()?
    } else {
        fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?
    };
    Some(text.trim().to_owned()).filter(|boot| !boot.is_empty())
}

/// Such as `macOS 26.1, aarch64`.
pub fn system() -> String {
    let arch = std::env::consts::ARCH;
    format!("{}, {arch}", if cfg!(target_os = "macos") { mac() } else { linux() })
}

fn linux() -> String {
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = text.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="));
    name.map_or_else(|| std::env::consts::OS.into(), |name| name.trim_matches('"').into())
}

fn mac() -> String {
    let file = "/System/Library/CoreServices/SystemVersion.plist";
    let text = fs::read_to_string(file).unwrap_or_default();
    let version = text.split_once("<key>ProductVersion</key>").and_then(|(_, rest)| {
        let (_, rest) = rest.split_once("<string>")?;
        Some(rest.split_once("</string>")?.0)
    });
    format!("macOS {}", version.unwrap_or_default())
}

/// When something was last written to this file.
pub(crate) fn changed_at_ms(file: &Path) -> Option<i64> {
    let changed = fs::metadata(file).ok()?.modified().ok()?;
    i64::try_from(changed.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}
