//! The ways out of a whole sandbox: what its hub opens, seen from a program in namespaces without a network.

use std::{path::Path, process::Stdio};

use crate::support::{Machine, SOON, run, tool};
use huxflux_sandbox::{Credential, Exit, Rules};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::Command,
    time::timeout,
};

/// Runs a script in a sandbox made by hand, as another program would make one.
async fn inside(exit: &Exit, folder: &Path) -> String {
    let mut command = Command::new("bwrap");
    command.args([
        "--unshare-all",
        "--die-with-parent",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
    ]);
    command.args(["--tmpfs", "/tmp", "--ro-bind"]).arg(folder).arg("/tmp/doors");
    let tool = tool();
    let helper = tool.helper.parent().unwrap();
    command.arg("--ro-bind").args([helper, helper]).arg("--").arg(&tool.helper).args(&tool.helper_arguments);
    command.env_clear().envs(&exit.environment).env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    let output = timeout(SOON, command.stdin(Stdio::null()).output()).await.unwrap().unwrap();
    String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned()
}

#[tokio::test]
async fn a_sandbox_reaches_its_hub_and_nothing_that_its_rules_refuse() {
    // Says here if bubblewrap doesn't work.
    let machine = Machine::new().await;
    assert_eq!(run(machine.shell("echo works")).await.trim(), "works");
    let hub = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = hub.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = hub.accept().await.unwrap();
            assert_ne!(stream.read(&mut [0; 1000]).await.unwrap(), 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 7\r\n\r\nthe-hub").await.unwrap();
        }
    });
    let hosts = vec!["api.example.com".parse().unwrap()];
    let credential =
        Credential::new(hosts, vec!["API_KEY".into()], "authorization", "Bearer s3cret").unwrap();
    let rules = Rules {
        hub: Some((address.ip().to_string(), address.port())),
        credentials: vec![credential],
        ..Rules::default()
    };
    let doors = machine.home.join("doors");
    fs::create_dir(&doors).await.unwrap();
    let script = format!(
        "curl -s -m 5 {hub}; echo; env; cat /tmp/doors/certificates.pem | head -n 1
         curl -s -m 5 -o /dev/null -w 'direct %{{http_code}}\n' --noproxy '*' http://{address}
         curl -s -m 5 -o /dev/null -w 'proxied %{{http_code}}\n' --noproxy '' http://{address}
         curl -s -m 5 -o /dev/null -w 'other %{{http_connect}}\n' https://other.example",
        hub = Exit::hub_url(),
    );
    let command = ["/bin/sh".to_owned(), "-c".into(), script];
    let open = async || {
        Exit::open(rules.clone(), address, &doors, "/tmp/doors", &machine.home, &command).await.unwrap()
    };
    let first = open().await;
    let said = inside(&first, &doors).await;
    for expected in ["the-hub", "direct 000", "proxied 403", "other 403", "BEGIN CERTIFICATE"] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
    assert!(said.contains("API_KEY=") && !said.contains("s3cret"), "{said}");

    // With new rules, the same places are used again. Closed, they lead nowhere.
    drop(first);
    let second = open().await;
    assert!(inside(&second, &doors).await.contains("the-hub"));
    let environment = second.environment.clone();
    drop(second);
    assert!(!doors.join("hub").exists() && !doors.join("proxy").exists(), "{environment:?}");
}
