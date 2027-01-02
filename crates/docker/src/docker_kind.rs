use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use huxflux_kernel::{Error, Result, SandboxId};
use huxflux_sandboxes::{Abilities, Blueprint, Found, SandboxKind};
use tokio::{fs, process::Command, sync::Mutex, time::timeout};

use crate::docker_command::{DOORS, EMPTY, HOME, LABEL, Login, PROGRAMS, Plan, container, run};

const PATIENCE: Duration = Duration::from_secs(60);
/// After this, the log says what takes so long.
const SLOW: Duration = Duration::from_secs(5);
/// The first start of an image downloads it.
const LONGEST_START: Duration = Duration::from_mins(20);

/// How to call Docker.
#[derive(Clone, Debug)]
pub struct Program {
    pub docker: PathBuf,
    /// Where each sandbox gets a folder.
    pub folder: PathBuf,
    /// Has `huxflux` and `hux`, for Linux.
    pub programs: PathBuf,
    /// What sandboxes share, so that the user signs in once. Nothing here reads it.
    pub logins: Vec<Login>,
    pub logins_folder: PathBuf,
    /// The number of the user and of their group.
    pub user: (u32, u32),
}

/// Makes the ways out of a sandbox.
#[async_trait::async_trait]
pub trait Exits: Send + Sync {
    /// Puts its sockets into `folder`, which programs in the sandbox see at `seen_at`. `home` and `programs` are as seen
    /// from there too.
    async fn open(
        &self,
        blueprint: &Blueprint,
        folder: &Path,
        seen_at: &str,
        home: &str,
        programs: &str,
    ) -> Result<Opened>;
}

/// The ways out close when `keep` is dropped.
pub struct Opened {
    /// What the first program in the sandbox needs to use them.
    pub environment: BTreeMap<String, String>,
    pub keep: Box<dyn Any + Send>,
}

pub struct Docker {
    program: Program,
    exits: Box<dyn Exits>,
    open: Mutex<HashMap<SandboxId, Box<dyn Any + Send>>>,
    /// Since the last check, no call failed. Every app that shows the sandboxes asks for it, and Docker is slow to answer.
    works: AtomicBool,
}

impl Docker {
    pub fn new(program: Program, exits: Box<dyn Exits>) -> Self {
        Self { program, exits, open: Mutex::default(), works: AtomicBool::new(false) }
    }

    async fn call(&self, arguments: &[String], patience: Duration) -> Result<String> {
        let mut command = Command::new(&self.program.docker);
        command.args(arguments).stdin(Stdio::null()).kill_on_drop(true);
        let failed = |why: String| {
            self.works.store(false, Ordering::Relaxed);
            Error::conflict("docker_failed", why)
        };
        let mut output = std::pin::pin!(command.output());
        let soon = timeout(SLOW, &mut output).await;
        let output = if let Ok(output) = soon {
            Ok(output)
        } else {
            let what = arguments.first().map(String::as_str).unwrap_or_default();
            tracing::warn!("Docker takes long for `{what}`");
            timeout(patience, output).await
        };
        let output = match output {
            Ok(Ok(output)) => output,
            Ok(Err(error)) if error.kind() == ErrorKind::NotFound => {
                return Err(failed("Docker isn't installed on the hub's computer.".into()));
            }
            Ok(Err(error)) => return Err(failed(format!("Docker can't be started: {error}"))),
            Err(_) => return Err(failed("Docker didn't answer in time.".into())),
        };
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(failed(format!("Docker said: {}", String::from_utf8_lossy(&output.stderr).trim())))
    }

    async fn is_running(&self, id: SandboxId) -> Result<bool> {
        Ok(self.running().await?.contains(&id))
    }

    async fn running(&self) -> Result<Vec<SandboxId>> {
        let format = format!("--format={{{{.Label \"{LABEL}\"}}}}");
        let arguments = ["ps".into(), format!("--filter=label={LABEL}"), format];
        let listed = self.call(&arguments, PATIENCE).await?;
        Ok(listed.lines().filter_map(|line| line.trim().parse().ok()).collect())
    }

    async fn delete_container(&self, id: SandboxId) -> Result<()> {
        // With `--force`, one that doesn't exist is no error.
        self.call(&["rm".into(), "--force".into(), container(id)], PATIENCE).await.map(drop)
    }

    fn folder(&self, id: SandboxId) -> PathBuf {
        self.program.folder.join(id.to_string())
    }
}

#[async_trait::async_trait]
impl SandboxKind for Docker {
    fn name(&self) -> &'static str {
        "docker"
    }

    fn title(&self) -> &'static str {
        "Container (Docker)"
    }

    fn abilities(&self) -> Abilities {
        Abilities::local()
    }

    async fn check(&self) -> std::result::Result<(), String> {
        if !cfg!(target_os = "linux") {
            return Err("Containers work only if the hub runs on Linux.".into());
        }
        for name in ["huxflux", "hux"] {
            if !self.program.programs.join(name).is_file() {
                return Err(format!("`{name}` is missing next to the running program."));
            }
        }
        if self.works.load(Ordering::Relaxed) {
            return Ok(());
        }
        let arguments = ["version".into(), "--format={{.Server.Os}}".into()];
        let answer = self.call(&arguments, PATIENCE).await.map_err(|error| {
            format!("{} Install Docker and start it, and let your user use it.", error.message())
        })?;
        if answer.trim() != "linux" {
            return Err("Docker must run Linux containers.".into());
        }
        self.works.store(true, Ordering::Relaxed);
        Ok(())
    }

    async fn start(&self, blueprint: &Blueprint) -> Result<()> {
        let id = blueprint.id;
        let folder = self.folder(id);
        let (home, doors) = (folder.join("home"), folder.join("doors"));
        let mut open = self.open.lock().await;
        // The old ways out close first, so that a failure leaves none.
        open.remove(&id);
        for folder in [&home, &doors] {
            fs::create_dir_all(folder).await?;
        }
        for login in &self.program.logins {
            let folder = self.program.logins_folder.join(&login.name);
            make_private(&folder).await?;
            for closed in &login.closed {
                make_private(&folder.join(closed)).await?;
            }
        }
        make_private(&self.program.logins_folder.join(EMPTY)).await?;
        if let Some(token) = &blueprint.token {
            write_private(&doors.join("token"), token.reveal()).await?;
        }
        let opened = self.exits.open(blueprint, &doors, DOORS, HOME, PROGRAMS).await?;
        if !self.is_running(id).await? {
            self.delete_container(id).await?;
            let plan = Plan {
                id,
                image: &blueprint.image,
                user: self.program.user,
                folder: &folder,
                programs: &self.program.programs,
                environment: &opened.environment,
                logins: &self.program.logins,
                logins_folder: &self.program.logins_folder,
            };
            let arguments = run(&plan).ok_or_else(|| {
                let text = format!("Docker can't use {}, because of its name.", folder.display());
                Error::conflict("docker_failed", text)
            })?;
            self.call(&arguments, LONGEST_START).await?;
        }
        open.insert(id, opened.keep);
        Ok(())
    }

    async fn stop(&self, id: SandboxId) -> Result<()> {
        self.open.lock().await.remove(&id);
        self.delete_container(id).await
    }

    async fn remove(&self, id: SandboxId) -> Result<()> {
        self.stop(id).await?;
        match fs::remove_dir_all(self.folder(id)).await {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    async fn list(&self) -> Result<Vec<Found>> {
        // Only those with a folder here, because another hub can use the same Docker.
        let mut entries = match fs::read_dir(&self.program.folder).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let running = self.running().await?;
        let mut found = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            if let Ok(id) = entry.file_name().to_string_lossy().parse() {
                found.push(Found { id, is_running: running.contains(&id), since_ms: None });
            }
        }
        Ok(found)
    }
}

async fn write_private(path: &Path, text: &str) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await?;
    tokio::io::AsyncWriteExt::write_all(&mut file, text.as_bytes()).await?;
    file.sync_all().await?;
    Ok(())
}

/// Agents can change what is in these folders, so this never follows a link there.
async fn make_private(folder: &Path) -> Result<()> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent).await?;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    match builder.create(folder).await {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
        _ if fs::symlink_metadata(folder).await?.is_dir() => Ok(()),
        _ => Err(Error::conflict("docker_failed", format!("{} isn't a folder.", folder.display()))),
    }
}
