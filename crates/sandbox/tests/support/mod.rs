//! A machine with a home folder and secrets, and a shell that runs restricted on it.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use huxflux_hux::{INSIDE, run_inside};
use huxflux_sandbox::{Places, Ready, Restricted, Rules, Tool};
use tempfile::TempDir;
use tokio::{fs, process::Command, time::timeout};

pub(crate) const SOON: Duration = Duration::from_secs(20);
pub(crate) const SECRET: &str = "the-users-secret";

#[expect(clippy::disallowed_methods, reason = "this is `hux` then, and not a test")]
pub(crate) fn hux_if_asked() {
    if let Ok(plan) = std::env::var(INSIDE) {
        std::process::exit(run_inside(&plan).unwrap().into());
    }
}

pub(crate) struct Machine {
    _files: TempDir,
    pub(crate) home: PathBuf,
    pub(crate) work: PathBuf,
}

pub(crate) fn tool() -> Tool {
    Tool {
        program: "bwrap".into(),
        helper: std::env::current_exe().unwrap(),
        helper_arguments: ["inside", "--exact", "--nocapture"].map(Into::into).into(),
        certificates: None,
    }
}

impl Machine {
    pub(crate) async fn new() -> Self {
        if let Err(why) = tool().check().await {
            panic!("The limits can't be tested here, which is not a pass. {why}");
        }
        let files = TempDir::new().unwrap();
        let home = files.path().canonicalize().unwrap().join("home");
        let work = home.join("code/app");
        for folder in ["code/app", ".ssh", ".huxflux/runner"] {
            fs::create_dir_all(home.join(folder)).await.unwrap();
        }
        for file in [".ssh/id", ".huxflux/runner/runner.db", ".bashrc", "code/other"] {
            fs::write(home.join(file), SECRET).await.unwrap();
        }
        Self { _files: files, home, work }
    }

    pub(crate) fn shell(&self, script: &str) -> Restricted {
        Restricted {
            home: self.home.clone(),
            scratch: self.home.join(".huxflux/runner/restricted"),
            folder: self.work.clone(),
            program: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into()],
            environment: BTreeMap::from([("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into())]),
            places: Places { change: vec![self.work.clone()], ..Places::default() },
            sockets: Vec::new(),
            rules: Rules::default(),
            tools: None,
            terminal: false,
            back: false,
            makes_sandboxes: false,
        }
    }

    /// Everything the script printed. Limits often show as an error, so that is included.
    pub(crate) async fn run(&self, script: &str) -> String {
        run(self.shell(script)).await
    }

    pub(crate) async fn read(&self, name: impl AsRef<Path>) -> String {
        fs::read_to_string(self.home.join(name)).await.unwrap()
    }
}

pub(crate) fn command(ready: &Ready) -> Command {
    let mut command = Command::new(&ready.program);
    command
        .args(&ready.arguments)
        .env_clear()
        .envs(&ready.environment)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    // `bwrap` itself is looked up there.
    command.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    command
}

pub(crate) async fn run(restricted: Restricted) -> String {
    run_with(&tool(), restricted).await
}

pub(crate) async fn run_with(tool: &Tool, restricted: Restricted) -> String {
    let ready = tool.prepare(restricted).await.unwrap();
    let output = timeout(SOON, command(&ready).output()).await.unwrap().unwrap();
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    // What the test program says before it becomes `hux`.
    text.trim_start().trim_start_matches("running 1 test\n").to_owned()
}

pub(crate) async fn until(path: &Path) {
    let waiting = async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
}
