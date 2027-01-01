//! The line that the user copies into the terminal, with the real script and real downloads.
#![cfg(unix)]
#![cfg_attr(not(target_os = "linux"), expect(clippy::disallowed_methods, reason = "short test helpers"))]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};

use huxflux_testkit::{Releases, archive};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    time::{sleep, timeout},
};

use crate::{
    service::STAND_IN,
    support::{Computer, SOON, write_settings},
    updates::{publish, script},
};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh");

struct New {
    computer: Computer,
    user_home: PathBuf,
    releases: Releases,
}

impl New {
    async fn new() -> Self {
        let (computer, releases) = (Computer::untouched("").await, Releases::start().await);
        let home = computer.home.path();
        let mut settings: Value =
            serde_json::from_slice(&fs::read(home.join("settings.json")).unwrap()).unwrap();
        settings["updates"] = json!({ "from": releases.place, "key": releases.key() });
        write_settings(home, &settings).await;
        publish(&releases, "1.0.0", "");
        let user_home = home.join("user");
        fs::create_dir_all(user_home.join("tools")).unwrap();
        fs::write(user_home.join(".zshrc"), "alias a=b\n").unwrap();
        Self { computer, user_home, releases }
    }

    /// On a Mac there is the real one.
    fn with_services(self) -> Self {
        if cfg!(target_os = "linux") {
            let stand_in = self.user_home.join("tools/systemctl");
            fs::write(&stand_in, STAND_IN).unwrap();
            fs::set_permissions(stand_in, fs::Permissions::from_mode(0o755)).unwrap();
        }
        self
    }

    fn link(&self) -> PathBuf {
        self.user_home.join(".local/bin/huxflux")
    }

    fn command(&self, program: &str, arguments: &[&str]) -> Command {
        let mut command = Command::new(program);
        let tools = self.user_home.join("tools");
        command.args(arguments).env("HUXFLUX_HOME", self.computer.home.path()).env("HOME", &self.user_home);
        command.env("HUXFLUX_LISTEN", self.computer.address.to_string()).env("SHELL", "/bin/zsh");
        command.env("HUXFLUX_RELEASES", self.releases.place.as_str()).env_remove("ZDOTDIR");
        command.env("PATH", format!("{}:/usr/local/bin:/usr/bin:/bin:/usr/sbin", tools.display()));
        command.stdin(Stdio::null()).kill_on_drop(true);
        command
    }

    /// Returns whether it worked, and all it said.
    async fn run(&self, program: &str, arguments: &[&str]) -> (bool, String) {
        // Without a terminal, which the one who runs the tests may have.
        let arguments = [&[program], arguments].concat();
        let detached = "import os,sys; os.setsid(); os.execvp(sys.argv[1], sys.argv[1:])";
        let mut command = self.command("python3", &[&["-c", detached], &*arguments].concat());
        let output = command.output().await.unwrap();
        (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
    }

    async fn installs(&self, options: &[&str]) -> String {
        let (worked, said) = self.run("sh", &[&[SCRIPT], options].concat()).await;
        assert!(worked, "{said}");
        said
    }

    async fn uninstalls(&self, options: &[&str]) -> String {
        let link = self.link();
        let (worked, said) = self.run(link.to_str().unwrap(), &[&["uninstall"], options].concat()).await;
        assert!(worked, "{said}");
        said
    }

    /// After an update, the hub starts a second time once no agent works.
    async fn until_version(&self, version: &str) {
        let url = format!("http://{}/v1/health", self.computer.address);
        let waiting = async {
            loop {
                if let Ok(answer) = reqwest::get(&url).await
                    && answer.json::<Value>().await.is_ok_and(|health| health["version"] == version)
                {
                    return;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(SOON, waiting).await.expect("the hub should run this version");
    }

    fn profile(&self) -> String {
        fs::read_to_string(self.user_home.join(".zshrc")).unwrap()
    }
}

/// So that nothing runs on after a failed test.
impl Drop for New {
    fn drop(&mut self) {
        let program = self.computer.home.path().join("programs/current/huxflux");
        self.command(program.to_str().unwrap(), &["service", "remove"]).as_std_mut().output().ok();
    }
}

#[tokio::test]
async fn one_line_installs_updates_and_repairs_and_one_word_takes_it_away() {
    let new = New::new().await.with_services();
    let said = new.installs(&[]).await;
    for part in
        ["Huxflux 1.0.0 is installed", "✓ Fake", "runs in the background at", "a new line in ~/.zshrc"]
    {
        assert!(said.contains(part), "{part}: {said}");
    }
    new.until_version("1.0.0").await;
    assert!(new.profile().contains(".local/bin"), "{}", new.profile());

    publish(&new.releases, "1.1.0", "");
    let said = new.installs(&[]).await;
    assert!(said.contains("Updated from 1.0.0 to 1.1.0"), "{said}");
    new.until_version("1.1.0").await;

    let program = new.computer.home.path().join("programs/versions/1.1.0/huxflux");
    fs::remove_file(&program).unwrap();
    new.installs(&[]).await;
    assert!(program.is_file());

    let own = new.computer.home.path().join("own.txt");
    fs::write(&own, "").unwrap();
    let said = new.uninstalls(&[]).await;
    assert!(said.contains("Your data is still in"), "{said}");
    assert!(tokio::net::TcpStream::connect(new.computer.address).await.is_err());
    assert!(!new.link().is_symlink() && !new.computer.home.path().join("programs").exists());
    assert!(new.computer.home.path().join("hub/hub.db").exists());
    assert_eq!(new.profile(), "alias a=b\n");

    new.installs(&["--yes"]).await;
    new.uninstalls(&["--delete-data"]).await;
    assert!(own.exists());
    for ours in ["hub", "runner", "logs", "programs", "settings.json"] {
        assert!(!new.computer.home.path().join(ours).exists(), "{ours}");
    }
}

/// Such as a container.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn without_services_it_says_how_to_start_it() {
    let new = New::new().await;
    fs::write(new.user_home.join("tools/systemctl"), "#!/bin/sh\necho no bus >&2\nexit 1\n").unwrap();
    let all = fs::Permissions::from_mode(0o755);
    fs::set_permissions(new.user_home.join("tools/systemctl"), all).unwrap();
    let said = new.installs(&[]).await;
    assert!(said.contains("! It can't start with this computer"), "{said}");
    assert!(said.contains("`huxflux` starts it"), "{said}");
    publish(&new.releases, "1.1.0", "");
    let (worked, said) = new.run("sh", &[SCRIPT, "--no-start"]).await;
    assert!(!worked && said.contains("1.0.0 stays until Huxflux runs"), "{said}");
}

#[tokio::test]
async fn nothing_is_installed_from_a_damaged_or_missing_download() {
    let new = New::new().await;
    let name = format!("server-stable/{}", "huxflux-1.0.0.tar.gz");
    new.releases.put(&name, b"something else");
    let (worked, said) = new.run("sh", &[SCRIPT]).await;
    assert!(!worked && said.contains("isn't what was released"), "{said}");
    let (worked, said) = new.run("sh", &[SCRIPT, "--beta"]).await;
    assert!(!worked && said.contains("There is no beta version"), "{said}");
    assert!(!new.link().is_symlink() && !new.computer.home.path().join("programs").exists());
}

/// What GitHub runs to make a release, without the building and signing.
#[tokio::test]
async fn the_description_that_is_released_fits_the_script_and_the_program() {
    let new = New::new().await;
    let folder = new.user_home.join("release");
    fs::create_dir(&folder).unwrap();
    let name = format!("huxflux-2.0.0-{}.tar.gz", huxflux_releases::target());
    let program = script("2.0.0", "");
    fs::write(folder.join(&name), archive(&[("huxflux", &program), ("hux", b"#!/bin/sh\n")])).unwrap();
    let describing = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/describe-server-release.mjs");
    // Where it is depends on the computer, so this one has the usual `PATH`.
    let described = Command::new("node").args([describing, "2.0.0"]).arg(&folder).output().await.unwrap();
    assert!(described.status.success(), "{described:?}");
    new.releases.put(&format!("server-stable/{name}"), &fs::read(folder.join(name)).unwrap());
    for channel in ["stable", "beta"] {
        let described = folder.join(format!("server-{channel}/release.json"));
        new.releases.announce(channel, &fs::read_to_string(described).unwrap());
        let option: &[&str] = if channel == "beta" { &["--no-start", "--beta"] } else { &["--no-start"] };
        let said = new.installs(option).await;
        assert!(said.contains("Huxflux 2.0.0 is installed"), "{said}");
        fs::remove_dir_all(new.computer.home.path().join("programs")).unwrap();
    }
}

#[tokio::test]
async fn a_program_of_the_user_with_the_same_name_is_named() {
    let new = New::new().await;
    symlink("/bin/sh", new.user_home.join("tools/huxflux")).unwrap();
    fs::create_dir_all(new.link().parent().unwrap()).unwrap();
    fs::write(new.link(), "theirs").unwrap();
    let said = new.installs(&["--no-start"]).await;
    assert!(said.contains("is another program"), "{said}");
    assert_eq!(fs::read_to_string(new.link()).unwrap(), "theirs");
}

/// With a terminal that answers.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn in_a_terminal_it_asks_one_question() {
    let new = New::new().await.with_services();
    let answers = async |command: &str, answer: &[u8]| {
        let mut asked = new.command("script", &["-qec", command, "/dev/null"]);
        asked.env("SHELL", "/bin/sh");
        let mut asked = asked.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        asked.stdin.as_mut().unwrap().write_all(answer).await.unwrap();
        String::from_utf8(asked.wait_with_output().await.unwrap().stdout).unwrap()
    };
    let install = format!("sh -c 'cat {SCRIPT} | sh'");
    let said = answers(&install, b"n\n").await;
    assert_eq!(said.matches("[Y/n]").count(), 1, "{said}");
    assert!(tokio::net::TcpStream::connect(new.computer.address).await.is_err());
    let said = answers(&install, b"\n").await;
    assert!(said.contains("runs in the background at"), "{said}");
    let uninstall = format!("{} uninstall", new.link().display());
    let said = answers(&uninstall, b"yes\n").await;
    assert!(said.contains("Your data is still in"), "{said}");
}
