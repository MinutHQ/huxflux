use std::{
    fmt,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    str::FromStr,
    time::Duration,
};

use futures_util::StreamExt;
use huxflux_kernel::{Error, FileHasher, Result};
use jiff::Timestamp;
use semver::Version;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::{
    fs,
    io::AsyncWriteExt,
    process::Command,
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::{
    releases_release::{Program, Release, target},
    releases_source::{Source, checked, unreachable},
    releases_unpack::unpack,
};

const LARGEST_ARCHIVE: u64 = 1024 * 1024 * 1024;
/// A new program is checked by the system the first time, which can take a while on a Mac.
const TO_ANSWER: Duration = Duration::from_secs(60);
const BUSY: Duration = Duration::from_millis(50);

const ATTEMPT: &str = "attempt.json";
const OUTCOME: &str = "outcome.json";

/// A change from one version to another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub from: Version,
    pub to: Version,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    #[serde(flatten)]
    pub attempt: Attempt,
    pub at: Timestamp,
    /// Why the old version is used again, for the user.
    pub problem: Option<String>,
}

/// What the hub asks the process that started it, as a line of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Start the hub again with another version. Agents go on.
    Switch(Version),
    /// Start everything else again too. No agent is working.
    Finish,
}

impl fmt::Display for Order {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Switch(version) => write!(f, "switch {version}"),
            Self::Finish => f.write_str("finish"),
        }
    }
}

impl FromStr for Order {
    type Err = Error;

    fn from_str(line: &str) -> Result<Self> {
        match line.split_once(' ') {
            Some(("switch", version)) => Ok(Self::Switch(version.parse()?)),
            None if line == "finish" => Ok(Self::Finish),
            _ => Err(Error::invalid("unknown_order", "This isn't something the hub can ask for.")),
        }
    }
}

/// The versions on this computer: a folder for each, and a link to the one that is used.
#[derive(Clone, Debug)]
pub struct Programs {
    folder: PathBuf,
}

impl Programs {
    /// `home` is where Huxflux keeps its data.
    pub fn new(home: &Path) -> Self {
        Self { folder: home.join("programs") }
    }

    /// The database as it was before the change.
    pub fn copy(&self) -> PathBuf {
        self.folder.join("before.db")
    }

    /// What a service and the user's `PATH` lead to, because it stays the same.
    pub fn link(&self) -> PathBuf {
        self.folder.join("current")
    }

    pub fn program(&self, version: &Version) -> PathBuf {
        self.version_folder(version).join("huxflux")
    }

    fn version_folder(&self, version: &Version) -> PathBuf {
        self.versions().join(version.to_string())
    }

    fn versions(&self) -> PathBuf {
        self.folder.join("versions")
    }

    /// Changes only in one step, so it is never half written.
    async fn write<T: Serialize>(&self, name: &str, content: &T) -> Result<()> {
        fs::create_dir_all(&self.folder).await?;
        let new = self.folder.join(format!("{name}.new"));
        let mut file = fs::File::create(&new).await?;
        file.write_all(&serde_json::to_vec(content)?).await?;
        file.sync_all().await?;
        fs::rename(&new, self.folder.join(name)).await?;
        Ok(())
    }

    /// Nothing if it isn't there, or can't be understood.
    async fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&fs::read(self.folder.join(name)).await.ok()?).ok()
    }

    /// The change that is going on, or that was interrupted.
    pub async fn attempt(&self) -> Option<Attempt> {
        self.read(ATTEMPT).await
    }

    pub async fn begin(&self, attempt: &Attempt) -> Result<()> {
        self.write(ATTEMPT, attempt).await
    }

    /// How the last change went.
    pub async fn outcome(&self) -> Option<Outcome> {
        self.read(OUTCOME).await
    }

    pub async fn end(&self, outcome: &Outcome) -> Result<()> {
        self.write(OUTCOME, outcome).await?;
        remove_file(&self.folder.join(ATTEMPT)).await
    }

    /// Whether `program` is one of these. One that a package manager or a developer made updates in another way.
    pub async fn has(&self, program: &Path) -> bool {
        let (program, versions) = tokio::join!(fs::canonicalize(program), fs::canonicalize(self.versions()));
        matches!((program, versions), (Ok(program), Ok(versions)) if program.starts_with(&versions))
    }

    /// The one that the link leads to.
    pub async fn current(&self) -> Option<Version> {
        fs::read_link(self.link()).await.ok()?.file_name()?.to_str()?.parse().ok()
    }

    /// In one step, so there is always one of them.
    pub async fn make_current(&self, version: &Version) -> Result<()> {
        let new = self.folder.join("current.new");
        remove_file(&new).await?;
        link(&Path::new("versions").join(version.to_string()), &new).await?;
        fs::rename(&new, self.link()).await?;
        Ok(())
    }

    /// Downloads it, checks it and puts it next to the others. Does nothing if it is there. `on_part` gets how many
    /// bytes have come.
    pub async fn add(&self, source: &Source, release: &Release, on_part: impl Fn(u64) + Send) -> Result<()> {
        let folder = self.version_folder(&release.version);
        if fs::try_exists(&folder).await? {
            return Ok(());
        }
        let program = release.programs.get(&target()).ok_or_else(|| {
            let text = format!("There is no update for this kind of computer ({}).", target());
            Error::conflict("no_program", text)
        })?;
        // Whatever an interrupted attempt left.
        let unfinished = self.folder.join("unfinished");
        remove_folder(&unfinished).await?;
        fs::create_dir_all(&unfinished).await?;
        fs::create_dir_all(self.versions()).await?;
        let added = self.prepare(source, release, program, &unfinished, on_part).await;
        if added.is_ok() {
            fs::rename(unfinished.join("version"), &folder).await?;
        }
        remove_folder(&unfinished).await?;
        added
    }

    async fn prepare(
        &self,
        source: &Source,
        release: &Release,
        program: &Program,
        unfinished: &Path,
        on_part: impl Fn(u64) + Send,
    ) -> Result<()> {
        let (archive, version) = (unfinished.join("archive"), unfinished.join("version"));
        let url = source.place(release.channel)?.join(&program.url)?;
        download(source, url, program, &archive, on_part).await?;
        fs::create_dir(&version).await?;
        let to = version.clone();
        spawn_blocking(move || unpack(&archive, &to)).await??;
        works(&version.join("huxflux"), &release.version).await
    }

    /// Keeps those, and deletes all others.
    pub async fn keep_only(&self, keep: &[Version]) -> Result<()> {
        let mut versions = match fs::read_dir(self.versions()).await {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            versions => versions?,
        };
        while let Some(entry) = versions.next_entry().await? {
            let is_kept = entry.file_name().to_str().and_then(|name| name.parse().ok());
            if !is_kept.is_some_and(|version| keep.contains(&version)) {
                remove_folder(&entry.path()).await?;
            }
        }
        Ok(())
    }
}

async fn download(
    source: &Source,
    url: url::Url,
    program: &Program,
    to: &Path,
    on_part: impl Fn(u64) + Send,
) -> Result<()> {
    let answer = source.get(url).await?;
    checked(&answer)?;
    let mut parts = answer.bytes_stream();
    let mut file = fs::File::create(to).await?;
    let (mut hasher, mut size) = (FileHasher::default(), 0);
    while let Some(part) = parts.next().await {
        let part = part.map_err(|error| unreachable(&error))?;
        size += part.len() as u64;
        if size > program.size.min(LARGEST_ARCHIVE) {
            return Err(not_the_same());
        }
        hasher.update(&part);
        file.write_all(&part).await?;
        on_part(size);
    }
    file.flush().await?;
    if hasher.finish() == program.sha256 { Ok(()) } else { Err(not_the_same()) }
}

/// Before anything depends on it. It can be made for another system, or need something that isn't here.
async fn works(program: &Path, version: &Version) -> Result<()> {
    let does_not = |why: String| {
        Error::conflict("update_does_not_run", format!("The new version doesn't run on this computer. {why}"))
    };
    let answer = timeout(TO_ANSWER, answer_of(program)).await;
    let answer = answer.map_err(|_| does_not("It doesn't answer.".into()))?;
    let answer = answer.map_err(|error| does_not(error.to_string()))?;
    let said = String::from_utf8_lossy(&answer.stdout);
    if answer.status.success() && said.trim() == format!("huxflux {version}") {
        return Ok(());
    }
    let problem = String::from_utf8_lossy(&answer.stderr);
    Err(does_not(problem.lines().next().unwrap_or("It has another version than it should.").to_owned()))
}

async fn answer_of(program: &Path) -> std::io::Result<Output> {
    loop {
        let mut asked = Command::new(program);
        let answer = asked.arg("--version").stdin(Stdio::null()).kill_on_drop(true).output().await;
        match answer {
            // A program that was started while this one was written still holds it, for a moment.
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => sleep(BUSY).await,
            answer => return answer,
        }
    }
}

fn not_the_same() -> Error {
    Error::conflict("update_damaged", "What was downloaded isn't what was released, so it is not used.")
}

#[cfg(unix)]
async fn link(to: &Path, at: &Path) -> std::io::Result<()> {
    fs::symlink(to, at).await
}

#[cfg(not(unix))]
async fn link(_to: &Path, _at: &Path) -> std::io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

async fn remove_file(path: &Path) -> Result<()> {
    missing_is_fine(fs::remove_file(path).await)
}

async fn remove_folder(path: &Path) -> Result<()> {
    missing_is_fine(fs::remove_dir_all(path).await)
}

fn missing_is_fine(removed: std::io::Result<()>) -> Result<()> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
