//! An agent with limits on a Mac gets a browser next to them: the real Chrome of this computer. What gets out of it is
//! tested in `pages`.
#![cfg(target_os = "macos")]

use std::time::Duration;

use huxflux_hux::{DONE, FAILED};
use huxflux_policy::{Caller::User, Scope};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::Browser;
use tokio::{
    net::TcpListener,
    process::Command,
    time::{sleep, timeout},
};

use crate::{
    hux::{command, hux, sockets},
    limits::{limits, said},
    support::{LIMITED, SOON},
    tools::with_tools,
};

async fn running(what: &str) -> usize {
    let all = Command::new("ps").args(["-A", "-ww", "-o", "args="]).output().await.unwrap();
    String::from_utf8_lossy(&all.stdout).lines().filter(|line| line.contains(what)).count()
}

#[tokio::test]
async fn an_agent_with_limits_has_one_that_ends_with_the_runner() {
    let mut machine = with_tools("", |setup| {
        hux(setup);
        limits(setup);
        #[expect(clippy::disallowed_methods, reason = "nothing runs yet")]
        std::fs::create_dir_all(setup.home.join("browsers/left/profile")).unwrap();
    })
    .await;
    let (runs_in, level) = LIMITED;
    let access = Some(Access { runs_in, level, profile: None, browser: Browser::Own });
    machine.hub.write(move |tx| set_access(tx, User, Scope::Default, access)).await.unwrap();
    let agent = machine.agent().await;
    let told = said(&machine, agent, "note").await;
    assert!(told.contains("You have a browser to test web pages with"), "{told}");

    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = service.local_addr().unwrap().port();
    let socket = &sockets(&machine).await[0];
    let (code, opened) = command(socket, &["browser", "open", &format!("localhost:{port}")]).await;
    assert_eq!(code, DONE, "{opened}");
    let (_, page) = command(socket, &["browser", "look"]).await;
    assert!(page.contains("is not allowed. The user can add it"), "{page}");
    let (code, refused) = command(socket, &["browser", "allow", &port.to_string()]).await;
    assert!(code == FAILED && refused.contains("Only the user can open a port"), "{refused}");
    assert!(timeout(Duration::from_millis(200), service.accept()).await.is_err(), "the page reached it");

    let all = machine.setup.home.join("browsers");
    assert!(!all.join("left").exists(), "what a killed runner left is deleted");
    let own = all.canonicalize().unwrap().display().to_string();
    assert!(running(&own).await > 0);
    machine.shut_down().await;
    let ended = async {
        while running(&own).await > 0 {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, ended).await.expect("Chrome ends with the runner");
}
