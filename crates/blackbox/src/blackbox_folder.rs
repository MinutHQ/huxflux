//! The folder with the reports. Only this user can open it, and it never gets large.
#![expect(
    clippy::disallowed_methods,
    reason = "these files are small, and callers run this where it may block"
)]

use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use huxflux_kernel::CrashId;
use huxflux_protocol::{CrashEnd, CrashPanic, CrashReport, CrashedPart};
use serde::{Serialize, de::DeserializeOwned};

use crate::{blackbox_hide::Hide, blackbox_panics::Panicked};

/// More would only repeat what the newest say.
const MOST_REPORTS: usize = 30;
/// A part that crashes again and again must not push out everything else.
const MOST_IN_A_ROW: usize = 5;
const ROW_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * ROW_MS;
const MOST_LINES: usize = 100;
/// Far more than any report. Something else isn't read.
const LARGEST_FILE: u64 = 1024 * 1024;
/// A panic that came earlier was not why it ended.
const BECAUSE_MS: i64 = 30 * 1000;
const REPORTED: &str = "reported.json";
const MOST_TIMES: usize = 1000;

/// What every report of this computer says.
#[derive(Clone, Debug)]
pub struct About {
    pub computer: String,
    pub version: String,
    pub system: String,
    /// The user's own home folder, whose name is taken out.
    pub user_home: Option<PathBuf>,
}

impl About {
    /// Asks the system, which can take a moment.
    pub fn here(version: &str) -> Self {
        Self {
            computer: gethostname::gethostname().to_string_lossy().into_owned(),
            version: version.into(),
            system: crate::blackbox_running::system(),
            user_home: std::env::home_dir(),
        }
    }
}

/// How a part ended.
#[derive(Clone, Debug)]
pub struct Crash {
    pub part: CrashedPart,
    pub plugin: Option<String>,
    pub at_ms: i64,
    pub ended: CrashEnd,
    /// To find what it wrote when it panicked.
    pub process: Option<u32>,
    pub log: Vec<String>,
}

/// Copies are the same folder. Everything here blocks for a moment.
#[derive(Clone, Debug)]
pub struct Blackbox {
    pub(crate) folder: PathBuf,
    pub about: About,
}

impl Blackbox {
    /// `home` is the folder with Huxflux's data.
    pub fn new(home: &Path, about: About) -> Self {
        Self { folder: home.join("crashes"), about }
    }

    /// Makes the report without saving it, so that it isn't lost on a full disk. `secrets` are taken out of it.
    pub fn report(&self, crash: Crash, secrets: &[String]) -> CrashReport {
        let hide = Hide::new(self.about.user_home.as_deref(), secrets);
        let Crash { part, plugin, at_ms, ended, process, log } = crash;
        let panicked: Option<Panicked> = process.and_then(|process| self.take_panic(process));
        let panicked = panicked.filter(|panicked| at_ms - panicked.at_ms <= BECAUSE_MS);
        let panic = panicked.map(|Panicked { message, place, .. }| CrashPanic {
            message: hide.lines(message.lines().take(MOST_LINES)).join("\n"),
            place: hide.line(&place),
        });
        // All of them, because a key over many lines can begin before those that are kept.
        let log = hide.lines(log);
        let first = log.len().saturating_sub(MOST_LINES);
        CrashReport {
            id: CrashId::generate(),
            part,
            lately: self.count(part, plugin.as_deref(), at_ms),
            plugin,
            computer: self.about.computer.clone(),
            at_ms,
            version: self.about.version.clone(),
            system: self.about.system.clone(),
            ended: CrashEnd { text: hide.line(&ended.text), ..ended },
            panic,
            log: log.into_iter().skip(first).collect(),
        }
    }

    /// Deletes what is too much.
    pub fn save(&self, report: &CrashReport) -> io::Result<()> {
        self.write(&format!("{}.json", report.id), report)?;
        let all = self.reports();
        let same = |other: &&CrashReport| {
            (other.part, &other.plugin) == (report.part, &report.plugin)
                && (report.at_ms - other.at_ms).abs() < ROW_MS
        };
        let row: Vec<_> = all.iter().filter(same).collect();
        // The first ones say how it began, and the newest how it is now.
        if row.len() > MOST_IN_A_ROW
            && let Some(extra) = row.get(1)
        {
            self.remove(extra.id)?;
        }
        for old in self.reports().iter().skip(MOST_REPORTS) {
            self.remove(old.id)?;
        }
        Ok(())
    }

    /// The newest first. What can't be read is left out.
    pub fn reports(&self) -> Vec<CrashReport> {
        let Ok(files) = fs::read_dir(&self.folder) else { return Vec::new() };
        let ids = files
            .flatten()
            .filter_map(|file| file.file_name().to_str()?.strip_suffix(".json")?.parse::<CrashId>().ok());
        let mut ids: Vec<_> = ids.collect();
        ids.sort_unstable_by(|one, other| other.cmp(one));
        ids.into_iter().filter_map(|id| self.read(&format!("{id}.json"))).collect()
    }

    pub fn remove(&self, id: CrashId) -> io::Result<()> {
        self.delete(&format!("{id}.json"))
    }

    /// Of a runner alone, what no hub got yet, the oldest first.
    pub fn unreported(&self) -> Vec<CrashReport> {
        let last: Option<CrashId> = self.read(REPORTED);
        let mut new = self.reports();
        new.retain(|report| report.part == CrashedPart::Runner && last.is_none_or(|last| report.id > last));
        new.reverse();
        new
    }

    /// The hub gets this one and all before it.
    pub fn reported(&self, id: CrashId) -> io::Result<()> {
        self.write(REPORTED, &id)
    }

    /// With this time.
    fn count(&self, part: CrashedPart, plugin: Option<&str>, at_ms: i64) -> u32 {
        let kind = serde_json::to_value(part).unwrap_or_default();
        let name = format!("times-{}.json", kind.as_str().unwrap_or_default());
        let mut times: Vec<(Option<String>, i64)> = self.read(&name).unwrap_or_default();
        times.push((plugin.map(ToOwned::to_owned), at_ms));
        times.retain(|(_, before)| (0..DAY_MS).contains(&(at_ms - before)));
        times.drain(..times.len().saturating_sub(MOST_TIMES));
        if let Err(error) = self.write(&name, &times) {
            tracing::warn!("counting crashes failed: {error}");
        }
        let same = times.iter().filter(|(other, _)| other.as_deref() == plugin).count();
        u32::try_from(same).unwrap_or(u32::MAX)
    }

    pub(crate) fn make_folder(&self) -> io::Result<()> {
        let mut folder = DirBuilder::new();
        folder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(&self.folder)
    }

    /// Complete or not at all, also when the computer stops in the middle.
    pub(crate) fn write(&self, name: &str, content: &impl Serialize) -> io::Result<()> {
        self.make_folder()?;
        let new = self.folder.join(format!("{name}.new"));
        let mut options = OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(content)?)?;
        file.sync_all()?;
        fs::rename(&new, self.folder.join(name))
    }

    pub(crate) fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let path = self.folder.join(name);
        let is_small = fs::metadata(&path).is_ok_and(|file| file.len() <= LARGEST_FILE);
        is_small.then(|| serde_json::from_slice(&fs::read(&path).ok()?).ok()).flatten()
    }

    pub(crate) fn delete(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.folder.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
