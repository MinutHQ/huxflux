//! On a Mac the real launchd. On Linux a stand-in for systemd, because tests can't rely on a real one.
#![cfg(unix)]
#![cfg_attr(not(target_os = "linux"), expect(clippy::disallowed_methods, reason = "short test helpers"))]

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    time::Duration,
};

use huxflux_testkit::fake_agent::{ARGUMENTS, SWITCH};
use serde_json::json;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

use crate::support::{Computer, SOON, agent, machine, say, until, write_settings};

/// Starts what the file says, with only the variables in there.
pub(crate) const STAND_IN: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin
unit="$HOME/.config/systemd/user/$3"
process=$(cat "$HOME/process" 2>/dev/null)
runs() { grep -qs '^State:.[^Z]' "/proc/$process/status"; }
case $2 in
  is-active) runs && echo active || { echo inactive; exit 3; } ;;
  start)
    variables=$(sed -n 's/^Environment=//p' "$unit" | tr '\n' ' ')
    eval "env -i HOME=\"$HOME\" $variables $(sed -n 's/^ExecStart=://p' "$unit") < /dev/null > /dev/null 2>&1 &"
    echo $! > "$HOME/process" ;;
  stop)
    kill "$process"
    while runs; do sleep 0.02; done ;;
esac
"#;

/// Removed also if the test fails.
struct Background {
    computer: Computer,
    user_home: PathBuf,
}

impl Background {
    async fn new() -> Self {
        let computer = Computer::untouched("").await;
        let user_home = computer.home.path().join("user");
        fs::create_dir_all(user_home.join("tools")).unwrap();
        // As the user has it, where the link can lead to another version later.
        symlink(env!("CARGO_BIN_EXE_huxflux"), user_home.join("tools/huxflux")).unwrap();
        // As an installed agent that only the user's terminal knows.
        symlink(std::env::current_exe().unwrap(), user_home.join("tools/fake-agent")).unwrap();
        if cfg!(target_os = "linux") {
            let stand_in = user_home.join("tools/systemctl");
            fs::write(&stand_in, STAND_IN).unwrap();
            fs::set_permissions(stand_in, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let fake = json!({
            "name": "fake", "title": "Fake", "arguments": ARGUMENTS, "environment": { SWITCH: "" },
            "program": "fake-agent", "needs": {},
        });
        write_settings(computer.home.path(), &json!({ "harnesses": [fake] })).await;
        Self { computer, user_home }
    }

    fn command(&self, word: &str) -> Command {
        let mut command = Command::new(self.user_home.join("tools/huxflux"));
        command.args(["service", word]).env("HUXFLUX_HOME", self.computer.home.path());
        command.env("HUXFLUX_LISTEN", self.computer.address.to_string());
        command.env("HOME", &self.user_home).env("PATH", self.user_home.join("tools"));
        command
    }

    async fn says(&self, word: &str, expected: &str) {
        let output = self.command(word).output().await.unwrap();
        let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        let log = fs::read_to_string(self.computer.home.path().join("logs/huxflux.log")).unwrap_or_default();
        assert!(output.status.success() && said.contains(expected), "{word}: {said}\n{log}");
    }

    /// The process that starts the others.
    async fn first(&self) -> Option<String> {
        let words = format!("huxflux start --in-background --home {}", self.computer.home.path().display());
        let found = Command::new("pgrep").args(["-f", &words]).output().await.unwrap();
        String::from_utf8(found.stdout).unwrap().lines().next().map(ToOwned::to_owned)
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.command("remove").as_std_mut().output().ok();
    }
}

#[tokio::test]
async fn it_runs_without_a_terminal_until_it_is_removed() {
    let background = Background::new().await;
    background.says("status", "isn't set up").await;
    background.says("install", "runs in the background at").await;
    background.says("status", "runs in the background at").await;
    let client = background.computer.client().await;
    let agent = agent(&client, &machine(&client).await).await;
    say(&client, &agent, "say hi").await;
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    until(&client, &format!("/v1/agents/{agent}/transcript"), |all| all.to_string().contains("\"hi\"")).await;

    background.says("remove", "doesn't run there any more").await;
    assert_eq!(background.first().await, None);
    assert!(tokio::net::TcpStream::connect(background.computer.address).await.is_err());
    let left = fs::read_dir(background.user_home.join(if cfg!(target_os = "macos") {
        "Library/LaunchAgents"
    } else {
        ".config/systemd/user"
    }))
    .unwrap()
    .count();
    assert_eq!(left, 0);
    background.says("status", "isn't set up").await;
    background.says("remove", "didn't run there").await;
    let log = fs::read_to_string(background.computer.home.path().join("logs/huxflux.log")).unwrap();
    assert!(log.contains("Huxflux runs at") && !log.contains('\u{1b}'), "{log}");
}

#[tokio::test]
async fn it_can_be_set_up_twice_and_comes_back_after_a_crash() {
    let background = Background::new().await;
    background.says("install", "runs in the background at").await;
    let first = background.first().await.unwrap();
    background.says("install", "runs in the background at").await;
    let second = background.first().await.unwrap();
    assert_ne!(first, second);
    if cfg!(target_os = "linux") {
        // Only the real systemd starts it again.
        return;
    }
    Command::new("kill").args(["-9", &second]).status().await.unwrap();
    let back = async {
        while background.first().await.is_none_or(|now| now == second) {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, back).await.expect("launchd starts it again");
}
