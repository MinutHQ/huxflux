#![cfg(unix)]

use crate::support::Computer;

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_knows_its_code_hosts() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let (_, body) = computer.client().await.get("/v1/code-hosts").await;
    let host = &body[0];
    assert_eq!(
        (host["id"].as_str(), host["pull"].as_str()),
        (Some("github.com"), Some("pull request")),
        "{body}"
    );
    assert!(host["problem"].is_null(), "nothing is asked before there is work");
}
