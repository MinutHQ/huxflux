//! What a program sees of others, and what is left of it.

use std::time::Duration;

use tokio::time::{sleep, timeout};

use crate::support::{Machine, SOON, command, run, tool};

#[cfg(target_os = "linux")]
/// Whether a program with this in its command line runs on the machine.
async fn runs(mark: &str) -> bool {
    let output = tokio::process::Command::new("pgrep").args(["-f", mark]).output().await.unwrap();
    output.status.success()
}

#[cfg(target_os = "linux")]
async fn until_gone(mark: &str) {
    let gone = async {
        while runs(mark).await {
            sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(timeout(SOON, gone).await.is_ok(), "{mark} still runs");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn it_sees_no_others_and_can_not_end_them() {
    let machine = Machine::new().await;
    let own = std::process::id();
    let output =
        machine.run(&format!("kill -9 {own}; ls -d /proc/[0-9]* | wc -l; echo $PPID; dmesg | head -1")).await;
    let seen = output.lines().find_map(|line| line.trim().parse::<u32>().ok()).unwrap();
    assert!(seen < 10, "{output}");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn nothing_is_left_running_when_it_ends() {
    let machine = Machine::new().await;
    // Numbers that nothing else on this machine sleeps for.
    let output = machine.run("(setsid nohup sleep 86321 >/dev/null 2>&1 &); sleep 0.1; echo done").await;
    assert_eq!(output, "done\n");
    until_gone("sleep 86321").await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn nothing_is_left_running_when_it_is_ended() {
    let machine = Machine::new().await;
    let script = "(setsid nohup sleep 86322 >/dev/null 2>&1 &); touch ready; sleep 86323";
    let ready = tool().prepare(machine.shell(script)).await.unwrap();
    let mut child = command(&ready).spawn().unwrap();
    let started = async {
        while !machine.work.join("ready").exists() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, started).await.unwrap();
    child.kill().await.unwrap();
    until_gone("sleep 8632[23]").await;
}

#[tokio::test]
async fn its_exit_code_and_its_own_environment_are_kept() {
    let machine = Machine::new().await;
    let mut shell = machine.shell("env; exit 7");
    shell.environment.insert("MINE".into(), "yes".into());
    let ready = tool().prepare(shell).await.unwrap();
    // As if Huxflux had been started with a password.
    let output = command(&ready).output().await.unwrap();
    assert_eq!(output.status.code(), Some(7));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("MINE=yes") && !text.contains("HUXFLUX_INSIDE") && !text.contains("CARGO"),
        "{text}"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn it_has_no_special_rights() {
    let machine = Machine::new().await;
    let output = machine.run("grep -E 'Cap(Eff|Prm|Bnd)|NoNewPrivs' /proc/self/status").await;
    assert_eq!(output.matches("0000000000000000").count(), 3, "{output}");
    assert!(output.contains("NoNewPrivs:\t1"), "{output}");
}

#[tokio::test]
async fn what_was_made_for_it_is_deleted() {
    let machine = Machine::new().await;
    run(machine.shell("echo x > $HOME/x && echo x > $TMPDIR/x")).await;
    let mut left = tokio::fs::read_dir(machine.home.join(".huxflux/runner/restricted")).await.unwrap();
    assert!(left.next_entry().await.unwrap().is_none());
}
