//! The real program, as a host starts it.

use std::process::Stdio;

use huxflux_kernel::hash_secret;
use huxflux_testkit::{Browser, IdentityProvider, RELAY_ID, RELAY_SECRET};
use huxflux_tunnel::{Session, bytes, dial, dial_as_hub, sign_in};
use reqwest::Client;
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use url::Url;

use crate::support::{SOON, next};

const HUB: &str = "a token that is long enough to be one";

pub(crate) fn program(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_huxflux-relay"));
    command.env_clear().env("HUXFLUX_RELAY_LISTEN", "127.0.0.1:0").env("NO_COLOR", "1");
    command.args(arguments).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

/// Returns once it listens, with its address.
pub(crate) async fn start(mut command: Command) -> (Child, Url) {
    let mut child = command.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let ready = async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if let Some((_, address)) = line.split_once("listening on ") {
                return address.to_owned();
            }
        }
        String::new()
    };
    let address = timeout(SOON, ready).await.unwrap();
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    (child, format!("http://{address}/").parse().unwrap())
}

#[tokio::test]
async fn it_starts_only_when_it_is_clear_who_may_use_it() {
    let hub = hash_secret(HUB);
    let issuer = ["--issuer", "https://id.example", "--client-id", "x", "--url", "https://relay.example"];
    for (arguments, secret, reason) in [
        (vec![], "", "say who may use this relay"),
        (vec!["--hubs", ""], "", "say who may use this relay"),
        (vec!["--hubs", "any", "--hubs", &hub], "", "not the address of a hub"),
        (vec!["--users", "example.com"], "", "needs --issuer"),
        (issuer.to_vec(), "secret", "needs --users"),
        ([&issuer[..], &["--users", "example.com"]].concat(), "", "secret is empty"),
        ([&issuer[..], &["--users", "example.com", "--hubs", "any"]].concat(), "secret", "not both"),
        ([&issuer[..], &["--users", "*"]].concat(), "secret", "neither an email address"),
        (
            vec![
                "--issuer",
                "http://id.example",
                "--client-id",
                "x",
                "--url",
                "https://r.example",
                "--users",
                "any",
            ],
            "secret",
            "https",
        ),
    ] {
        let mut command = program(&arguments);
        let folder = TempDir::new().unwrap();
        command.env("HUXFLUX_RELAY_CLIENT_SECRET", secret).current_dir(folder.path());
        let ended = timeout(SOON, command.output()).await.unwrap().unwrap();
        let text = String::from_utf8(ended.stderr).unwrap();
        assert!(!ended.status.success() && text.contains(reason), "{arguments:?}: {text}");
    }
}

#[tokio::test]
async fn a_hub_and_an_app_of_one_person_meet_and_it_stops_cleanly() {
    let (provider, folder) = (IdentityProvider::start().await, TempDir::new().unwrap());
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let (url, listen) = (format!("http://{free}"), free.to_string());
    let mut command = program(&["--issuer", &provider.issuer, "--client-id", RELAY_ID, "--url", &url]);
    let file = folder.path().join("relay.db");
    command.env("HUXFLUX_RELAY_CLIENT_SECRET", RELAY_SECRET).env("HUXFLUX_RELAY_FILE", &file);
    command.env("HUXFLUX_RELAY_USERS", "example.com").env("HUXFLUX_RELAY_LISTEN", listen);
    let (mut relay, url) = start(command).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let started = sign_in(&http, &url, "laptop").await.unwrap();
    assert_eq!(Browser::default().sign_in(started.address.as_str()).await.status, 200);
    let refresh = timeout(SOON, started.wait()).await.unwrap().unwrap().refresh;
    let session = Session::new(http.clone(), url.clone(), refresh);
    let access = session.access().await.unwrap();
    let at = |path: &str| url.join(path).unwrap();
    let mut hub = dial_as_hub(&http, at("v1/hub"), HUB, Some(&access)).await.unwrap();
    let path = format!("v1/connect/{}", hash_secret(HUB));
    let mut app = bytes(dial(&http, at(&path), Some(&access)).await.unwrap());
    let name = next(&mut hub).await.unwrap();
    let mut half = bytes(dial(&http, at(&format!("v1/accept/{name}")), None).await.unwrap());
    app.write_all(b"hello").await.unwrap();
    app.flush().await.unwrap();
    let mut text = [0; 5];
    timeout(SOON, half.read_exact(&mut text)).await.unwrap().unwrap();
    assert_eq!(&text, b"hello");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = tokio::fs::metadata(&file).await.unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only its own user can read it");
        let mut command = program(&["sign-out", "alice@example.com"]);
        let ended = command.env("HUXFLUX_RELAY_FILE", &file).output().await.unwrap();
        assert!(ended.status.success(), "{ended:?}");
        assert_eq!(session.hubs().await.unwrap_err().code(), "signed_out");
        let id = relay.id().unwrap().to_string();
        assert!(Command::new("kill").args(["-TERM", &id]).status().await.unwrap().success());
        assert!(timeout(SOON, relay.wait()).await.unwrap().unwrap().success());
        assert_eq!(next(&mut hub).await, None);
    }
}
