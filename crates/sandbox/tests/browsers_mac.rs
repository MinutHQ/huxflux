//! Why agents have no browser on a Mac. If one of these fails, macOS has changed, and it's worth another look.

use std::{path::Path, process::Stdio, time::Duration};

use tempfile::TempDir;
use tokio::{process::Command, time::timeout};

/// As open as Seatbelt can be.
const OPEN: [&str; 3] = ["/usr/bin/sandbox-exec", "-p", "(version 1)(allow default)"];
const CHROME: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

async fn ends_well(words: &[&str]) -> (bool, String) {
    let output = Command::new(words[0]).args(&words[1..]).output().await.unwrap();
    (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
}

#[tokio::test]
async fn nothing_in_a_sandbox_can_make_another() {
    let inner = [&OPEN[..], &["/usr/bin/true"]].concat();
    assert!(ends_well(&inner).await.0);
    let (is_done, problem) = ends_well(&[&OPEN[..], &inner].concat()).await;
    assert!(!is_done && problem.contains("sandbox_apply: Operation not permitted"), "{problem}");
}

/// Makes a picture of a page without a network, with a new profile and its own sandbox.
async fn makes_a_picture(around: &[&str]) -> bool {
    let folder = TempDir::new().unwrap();
    let picture = folder.path().join("picture.png");
    let own = format!("--user-data-dir={}", folder.path().join("profile").display());
    let to = format!("--screenshot={}", picture.display());
    let page = "data:text/html,<h1>Hello</h1>";
    let words =
        [around, &[CHROME, "--headless", "--no-first-run", "--use-mock-keychain", &own, &to, page]].concat();
    let mut command = Command::new(words[0]);
    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).kill_on_drop(true);
    let mut browser = command.spawn().unwrap();
    _ = timeout(Duration::from_secs(8), browser.wait()).await;
    picture.exists()
}

#[tokio::test]
async fn chrome_works_only_outside_of_a_sandbox() {
    assert!(Path::new(CHROME).exists(), "Chrome is missing, which is not a pass");
    assert!(makes_a_picture(&[]).await, "without limits");
    assert!(!makes_a_picture(&OPEN).await, "with limits that forbid nothing, except for another sandbox");
}
