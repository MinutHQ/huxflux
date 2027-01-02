//! Why an agent's browser on a Mac runs next to our limits and not inside of them. If one of these fails, macOS has
//! changed, and it's worth another look.

use std::{path::Path, process::Stdio, time::Duration};

use tempfile::TempDir;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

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

/// Whether it can make a picture of a page, and what it says. Without a network, with a new profile and its own sandbox.
async fn makes_a_picture(around: &[&str]) -> (bool, String) {
    let folder = TempDir::new().unwrap();
    let picture = folder.path().join("picture.png");
    let own = format!("--user-data-dir={}", folder.path().join("profile").display());
    let to = format!("--screenshot={}", picture.display());
    let page = "data:text/html,<h1>Hello</h1>";
    let words =
        [around, &[CHROME, "--headless", "--no-first-run", "--use-mock-keychain", &own, &to, page]].concat();
    let mut command = Command::new(words[0]);
    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut browser = command.kill_on_drop(true).spawn().unwrap();
    let (mut problems, mut said) = (browser.stderr.take().unwrap(), Vec::new());
    let reading =
        async { while !picture.exists() && matches!(problems.read_buf(&mut said).await, Ok(1..)) {} };
    _ = timeout(Duration::from_secs(25), reading).await;
    (picture.exists(), String::from_utf8_lossy(&said).into_owned())
}

#[tokio::test]
async fn chrome_works_outside_of_a_sandbox() {
    assert!(Path::new(CHROME).exists(), "Chrome is missing, which is not a pass");
    let (is_made, said) = makes_a_picture(&[]).await;
    assert!(is_made, "{said}");
}

#[tokio::test]
async fn chrome_can_not_protect_itself_inside_of_another_sandbox() {
    let (is_made, said) = makes_a_picture(&OPEN).await;
    assert!(!is_made && said.to_lowercase().contains("sandbox"), "{is_made}: {said}");
}
