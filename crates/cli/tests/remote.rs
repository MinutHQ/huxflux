use std::process::Output;

use crate::support::Computer;

fn text(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_without_a_screen_shows_a_qr_code_for_apps() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let early = computer.command(&["remote"]).output().await.unwrap();
    assert!(!early.status.success());
    assert!(String::from_utf8(early.stderr).unwrap().contains("Choose a relay first"));

    // Nothing listens there, and the hub keeps trying.
    text(computer.command(&["remote", "http://127.0.0.1:1"]).output().await.unwrap());
    assert_eq!(client.get("/v1/remote").await.1["relay"], "http://127.0.0.1:1/");
    let shown = text(computer.command(&["remote"]).output().await.unwrap());
    let last = shown.lines().last().unwrap();
    assert!(last.starts_with("huxflux://pair?relay=") && shown.lines().count() > 20, "{shown}");
    let page = ["remote", "--page", "https://app.example/start"];
    let shown = text(computer.command(&page).output().await.unwrap());
    assert!(shown.lines().last().unwrap().starts_with("https://app.example/start#huxflux://pair?relay="));
    let open = computer.command(&["remote", "--page", "http://app.example"]).output().await.unwrap();
    assert!(!open.status.success(), "anyone on the way could change that page");
    text(computer.command(&["remote", "off"]).output().await.unwrap());
    assert_eq!(client.get("/v1/remote").await.1["state"], "off");
}
