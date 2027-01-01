//! Running in the background and starting with the computer, as a service of the user, without the rights of an
//! administrator. It works the same with launchd on a Mac and with systemd on Linux.

use std::{
    env::{args_os, home_dir, join_paths},
    ffi::OsString,
    io::ErrorKind,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, bail, ensure};
use clap::Subcommand;
use huxflux_kernel::FileHash;
use huxflux_releases::running_program;
use tokio::{
    fs,
    net::TcpStream,
    time::{sleep, timeout},
};

use crate::{
    cli_launchd::Launchd,
    cli_log,
    cli_settings::{Settings, url},
    cli_systemd::Systemd,
};

/// Where programs of the user often are, from the top of the computer or from their home folder. A terminal knows these
/// from files that only shells read.
const USUAL: [&str; 9] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "~/.local/bin",
    "~/.bun/bin",
    "~/.cargo/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];
const TO_START: Duration = Duration::from_secs(20);
/// The runner gets 25 seconds to stop, and then the hub.
pub(crate) const SECONDS_TO_STOP: u32 = 60;

#[derive(Debug, Subcommand)]
pub(crate) enum ServiceCommand {
    /// Run in the background from now on, also after a restart of the computer. Run it again after changing `PATH`
    Install,
    /// Stop it, and don't start it with the computer any more. All data stays
    Remove,
    /// Show whether it runs
    Status,
}

/// How Huxflux runs on this computer now.
#[derive(Clone, Copy, Debug)]
pub(crate) enum State {
    InBackground,
    /// In a terminal, or something else has its address.
    Elsewhere,
    Off {
        is_set_up: bool,
    },
}

/// What was there when the user ran the command.
#[derive(Default)]
pub(crate) struct Given {
    pub(crate) log: String,
    pub(crate) listen: Option<SocketAddr>,
    /// Otherwise programs don't know how to show letters that English doesn't have.
    pub(crate) language: Option<String>,
}

/// What the system has to know.
#[derive(Debug)]
pub(crate) struct Plan {
    /// Different for each folder with data, so that they don't replace each other.
    pub(crate) name: String,
    pub(crate) file: PathBuf,
    /// The program first.
    pub(crate) command: Vec<String>,
    pub(crate) variables: Vec<(&'static str, String)>,
}

/// What starts programs in the background on this system.
#[async_trait::async_trait]
pub(crate) trait Manager: Send + Sync {
    /// `other` is there if it isn't for the usual folder with data.
    fn name(&self, other: Option<&str>) -> String;
    /// Of the file with the plan, in the user's home folder.
    fn file(&self, name: &str) -> PathBuf;
    fn text(&self, plan: &Plan) -> String;
    async fn is_running(&self, plan: &Plan) -> anyhow::Result<bool>;
    /// From now on, and whenever the user signs in.
    async fn start(&self, plan: &Plan) -> anyhow::Result<()>;
    /// Returns once it has ended, because a new one needs its address and its data.
    async fn stop(&self, plan: &Plan) -> anyhow::Result<()>;
    /// After its file was deleted.
    async fn forget(&self, plan: &Plan) -> anyhow::Result<()>;
    /// When it starts and ends by itself.
    async fn when(&self) -> &'static str;
}

fn manager() -> anyhow::Result<Box<dyn Manager>> {
    if cfg!(target_os = "macos") {
        return Ok(Box::new(Launchd));
    }
    ensure!(cfg!(target_os = "linux"), "Running in the background isn't built for this system yet.");
    Ok(Box::new(Systemd))
}

/// Starts the earlier version with the computer, if the user set that up.
pub(crate) fn earlier_service() -> Option<PathBuf> {
    let files = ["Library/LaunchAgents/com.huxflux.server.plist", ".config/systemd/user/huxflux.service"];
    let home = home_dir()?;
    files.iter().map(|file| home.join(file)).find(|file| file.exists())
}

pub(crate) async fn state(settings: &Settings) -> anyhow::Result<State> {
    let (manager, user_home) = (manager()?, home_dir().context("there is no home folder")?);
    let plan = Plan::new(&*manager, settings, &user_home, Given::default())?;
    Ok(if manager.is_running(&plan).await.unwrap_or(false) {
        State::InBackground
    } else if answers(settings, Duration::ZERO).await {
        State::Elsewhere
    } else {
        State::Off { is_set_up: fs::try_exists(&plan.file).await? }
    })
}

pub(crate) async fn remove(settings: &Settings) -> anyhow::Result<()> {
    run(settings, ServiceCommand::Remove, Given::default()).await.map(drop)
}

pub(crate) async fn run(
    settings: &Settings,
    command: ServiceCommand,
    given: Given,
) -> anyhow::Result<String> {
    let manager = manager()?;
    let user_home = home_dir().context("there is no home folder")?;
    let plan = Plan::new(&*manager, settings, &user_home, given)?;
    let log = cli_log::path(&settings.home);
    let (address, log) = (url(settings.listen), log.display());
    let is_set_up = fs::try_exists(&plan.file).await?;
    let text = match command {
        ServiceCommand::Install => {
            install(&*manager, &plan, settings).await?;
            ensure!(answers(settings, TO_START).await, "It doesn't answer yet. What it does is in {log}");
            format!("Huxflux runs in the background at {address}.\n{}", manager.when().await)
        }
        ServiceCommand::Remove => {
            let is_running = manager.is_running(&plan).await?;
            manager.stop(&plan).await?;
            remove_file(&plan).await?;
            manager.forget(&plan).await?;
            let now = if is_running || is_set_up { "doesn't run there any more" } else { "didn't run there" };
            format!("Huxflux {now}. Your data is still in {}.", settings.home.display())
        }
        ServiceCommand::Status => match (is_set_up, manager.is_running(&plan).await?) {
            (_, true) if answers(settings, Duration::from_secs(2)).await => {
                format!("Huxflux runs in the background at {address}.\n{}", manager.when().await)
            }
            (_, true) => format!("Huxflux runs in the background, but doesn't answer. See {log}"),
            (true, false) => {
                format!("Huxflux is set up, but doesn't run. `huxflux service install` starts it. See {log}")
            }
            (false, false) => "Huxflux isn't set up to run in the background.".into(),
        },
    };
    Ok(text)
}

async fn install(manager: &dyn Manager, plan: &Plan, settings: &Settings) -> anyhow::Result<()> {
    manager.stop(plan).await?;
    // Otherwise it would fail again and again in the background.
    if answers(settings, Duration::ZERO).await {
        bail!("Something already runs at {}. Stop it first.", url(settings.listen));
    }
    fs::create_dir_all(plan.file.parent().context("no folder")?).await?;
    // Renamed, so that nobody ever finds half of it.
    let new = plan.file.with_extension("new");
    fs::write(&new, manager.text(plan)).await?;
    fs::rename(&new, &plan.file).await?;
    let started = manager.start(plan).await;
    if started.is_err() {
        remove_file(plan).await?;
    }
    started
}

async fn remove_file(plan: &Plan) -> anyhow::Result<()> {
    match fs::remove_file(&plan.file).await {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| plan.file.display().to_string())
        }
        _ => Ok(()),
    }
}

async fn answers(settings: &Settings, patience: Duration) -> bool {
    let address = url(settings.listen);
    let address = address.trim_start_matches("http://");
    let trying = async {
        while TcpStream::connect(address).await.is_err() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    // It is tried once in any case.
    timeout(patience, trying).await.is_ok() || TcpStream::connect(address).await.is_ok()
}

impl Plan {
    fn new(
        manager: &dyn Manager,
        settings: &Settings,
        user_home: &Path,
        given: Given,
    ) -> anyhow::Result<Self> {
        let home = settings.home.to_str().context("the folder for data needs a name in plain text")?;
        let other = (settings.home != user_home.join(".huxflux"))
            .then(|| FileHash::of(home.as_bytes()).to_string().chars().take(12).collect::<String>());
        let name = manager.name(other.as_deref());
        let program = stable(&running_program()?, args_os().next(), settings.path());
        let program = program.to_str().context("the program needs a place with a name in plain text")?;
        let command = [program, "start", "--in-background", "--home", home, "--log", &given.log];
        // Only if it was asked for, because otherwise the settings say it.
        let listen = given.listen.iter().flat_map(|address| ["--listen".into(), address.to_string()]);
        let command: Vec<_> = command.map(ToOwned::to_owned).into_iter().chain(listen).collect();
        let mut variables = vec![("PATH", path(settings.path(), user_home)?)];
        variables.extend(given.language.map(|language| ("LANG", language)));
        let all = command.iter().chain(variables.iter().map(|(_, value)| value));
        ensure!(
            !all.into_iter().any(|text| text.contains(char::is_control)),
            "a name has a line break in it"
        );
        Ok(Self { file: user_home.join(manager.file(&name)), name, command, variables })
    }
}

/// How the user named the program, and not where a link leads to. So a link can lead to another version later.
fn stable(program: &Path, named: Option<OsString>, folders: &[PathBuf]) -> PathBuf {
    let same = |path: &PathBuf| {
        let real = |path: &Path| path.canonicalize().ok();
        path.is_absolute() && real(path).is_some() && real(path) == real(program)
    };
    let Some(named) = named.map(PathBuf::from) else { return program.into() };
    let given = std::path::absolute(&named).ok().filter(|_| named.components().count() > 1);
    let found = folders.iter().map(|folder| folder.join(&named));
    given.into_iter().chain(found).find(same).unwrap_or_else(|| program.into())
}

/// What the user's terminal has goes first, so the same programs are found.
fn path(known: &[PathBuf], user_home: &Path) -> anyhow::Result<String> {
    let in_home = |folder: &str| match folder.strip_prefix("~/") {
        Some(rest) => user_home.join(rest),
        None => folder.into(),
    };
    let mut all: Vec<PathBuf> = Vec::new();
    for folder in known.iter().cloned().chain(USUAL.map(in_home)) {
        // Another folder would be meant when it starts from somewhere else.
        if folder.is_absolute() && !all.contains(&folder) {
            all.push(folder);
        }
    }
    join_paths(all)?.into_string().ok().context("PATH has a folder whose name isn't plain text")
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "short test helpers")]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn plan(manager: &dyn Manager, home: &str, listen: Option<&str>) -> Plan {
        let settings = Settings::for_test(Path::new(home), "http://127.0.0.1:1");
        let listen = listen.map(|address| address.parse().unwrap());
        let given = Given { log: "info".into(), listen, language: Some("sv_SE.UTF-8".into()) };
        Plan::new(manager, &settings, Path::new("/home/me"), given).unwrap()
    }

    #[test]
    fn each_folder_with_data_has_its_own_and_none_is_that_of_the_earlier_version() {
        for (manager, file) in [
            (&Launchd as &dyn Manager, "Library/LaunchAgents/com.huxflux.background.plist"),
            (&Systemd, ".config/systemd/user/huxflux-background.service"),
        ] {
            let (usual, other) = (plan(manager, "/home/me/.huxflux", None), plan(manager, "/tmp/a", None));
            assert_eq!(usual.file, Path::new("/home/me").join(file));
            assert!(other.name != usual.name && other.name != plan(manager, "/tmp/b", None).name);
            assert_eq!(other.name, plan(manager, "/tmp/a", None).name);
        }
    }

    #[test]
    fn only_a_given_address_is_kept_because_the_settings_can_change() {
        let has_address = |listen| plan(&Systemd, "/tmp/a", listen).command.contains(&"--listen".to_owned());
        assert_eq!((has_address(Some("127.0.0.1:5000")), has_address(None)), (true, false));
    }

    #[test]
    fn the_folders_of_the_terminal_go_first_and_only_once() {
        let known = ["/home/me/node/bin", "/usr/bin", "relative", "", "/home/me/node/bin"];
        let found = path(&known.map(PathBuf::from), Path::new("/home/me")).unwrap();
        assert!(found.starts_with("/home/me/node/bin:/usr/bin:/opt/homebrew/bin:"), "{found}");
        assert!(!found.contains("relative") && !found.contains("::"), "{found}");
        assert_eq!(found.split(':').filter(|one| *one == "/usr/bin").count(), 1, "{found}");
    }

    #[cfg(unix)]
    #[test]
    fn the_service_starts_the_link_and_not_one_version() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for name in ["versions/1", "bin", "other"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let (version, link) = (root.join("versions/1/huxflux"), root.join("bin/huxflux"));
        std::fs::write(&version, "").unwrap();
        std::fs::write(root.join("other/huxflux"), "").unwrap();
        std::os::unix::fs::symlink(&version, &link).unwrap();
        let folders = [root.join("other"), root.join("bin")];
        let named = |name: &str| stable(&version, Some(name.into()), &folders);
        assert_eq!(named("huxflux"), link, "found in PATH, where another one comes first");
        assert_eq!(named(link.to_str().unwrap()), link);
        assert_eq!(named("something"), version);
        assert_eq!(stable(&version, None, &folders), version);
    }
}
