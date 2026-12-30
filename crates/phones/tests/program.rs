use std::{path::Path, process::Stdio};

use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpListener,
    process::Command,
    time::timeout,
};

use crate::support::{SECRET, SOON, World, outcome};

fn program(folder: &Path, port: u16) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_huxflux-push"));
    command.env_clear().kill_on_drop(true).stderr(Stdio::piped());
    command.args(["--listen", &format!("127.0.0.1:{port}"), "--url", &format!("http://127.0.0.1:{port}")]);
    command.arg("--apps").arg(folder.join("apps.json")).arg("--file").arg(folder.join("other.db"));
    command
}

#[tokio::test]
async fn the_real_program_passes_messages_on() {
    let mut world = World::start().await;
    // Its own address is part of what hubs sign, so the port has to be known before.
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let mut command = program(world.folder.path(), port);
    let mut running = command.env("HUXFLUX_PUSH_SECRET", SECRET).spawn().unwrap();
    let mut lines = BufReader::new(running.stderr.take().unwrap()).lines();
    let line = timeout(SOON, lines.next_line()).await.unwrap().unwrap().unwrap();
    assert!(line.contains("listening on"), "{line}");
    world.url = format!("http://127.0.0.1:{port}");
    assert_eq!(world.http.get(format!("{}/health", world.url)).send().await.unwrap().status(), 200);
    assert_eq!(outcome(world.iphone(1).await.show().await), "sent");
    assert_eq!(world.apple.received().len(), 1);
}

#[tokio::test]
async fn the_program_says_what_is_missing() {
    let world = World::start().await;
    let output = program(world.folder.path(), 0).output().await.unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success() && said.contains("HUXFLUX_PUSH_SECRET is missing"), "{said}");
}
