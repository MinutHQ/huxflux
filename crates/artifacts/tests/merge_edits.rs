use crate::support::{Maker, hub, load, maker, run, titled};
use huxflux_artifacts::{Edited, NewVersion, manifest, save_edited, text_of, tools};
use huxflux_commonartifacts::{By, Person};
use huxflux_kernel::ArtifactId;
use huxflux_policy::Attempted;
use huxflux_testkit::Hub;
use serde_json::json;

const OLD: &str = "# Plan\n\nOn Monday.\n\nThe end.\n";

async fn edit(hub: &Hub, id: ArtifactId, base: u32, text: &str) {
    let person = Person { id: "1".into(), name: "Ada".into(), avatar: None };
    let by = vec![By { person: Some(person), agent: None }];
    let edited = Edited { artifact: id, base, content: text.into(), by };
    let files = hub.files.clone();
    run(hub, move |tx| save_edited(tx, &files, edited)).await.unwrap();
}

/// What the agent's tool says.
async fn publish(
    hub: &Hub,
    maker: Maker,
    id: ArtifactId,
    base: u32,
    files: &[(&str, &[u8])],
) -> Result<String, &'static str> {
    let number = load(hub, id).await.artifact.number;
    let files = maker.send(hub, files).await;
    let arguments = json!({ "files": files, "artifact": number, "base": base });
    let (live, files) = (hub.live.clone(), hub.files.clone());
    let answer = run(hub, move |tx| tools(&live, &files)[0].call(tx, maker.caller(), arguments)).await?;
    match answer {
        Attempted::Done(text) => Ok(text),
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

async fn text(hub: &Hub, id: ArtifactId, number: u32) -> String {
    let (manifest, _) = hub.read(move |connection| manifest(connection, id, number)).await;
    text_of(&hub.files, &manifest, 10_000).unwrap()
}

async fn made(hub: &Hub, maker: Maker, name: &str, content: &str) -> ArtifactId {
    let files = maker.send(hub, &[(name, content.as_bytes())]).await;
    maker.publish(hub, NewVersion { files, ..titled("Plan") }).await.unwrap().id
}

#[tokio::test]
async fn edits_since_the_version_that_an_agent_read_come_into_its_own() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = made(&hub, maker, "plan.md", OLD).await;
    edit(&hub, id, 1, &OLD.replace("# Plan", "# Our plan")).await;
    edit(&hub, id, 2, &OLD.replace("# Plan", "# Our big plan")).await;
    let new = OLD.replace("Monday", "Friday");
    let answer = publish(&hub, maker, id, 1, &[("plan.md", new.as_bytes()), ("more.txt", b"more")]).await;
    assert!(answer.unwrap().contains("People edited it"));
    assert_eq!(text(&hub, id, 4).await, "# Our big plan\n\nOn Friday.\n\nThe end.\n");
    let (whole, _) = hub.read(move |connection| manifest(connection, id, 4)).await;
    assert_eq!(whole.files.len(), 2, "its other files are there too");
    assert_eq!(load(&hub, id).await.versions[3].made_by, Some(maker.agent));
}

#[tokio::test]
async fn what_another_agent_made_meanwhile_is_never_merged() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = made(&hub, maker, "plan.md", OLD).await;
    edit(&hub, id, 1, "# Edited\n").await;
    publish(&hub, maker, id, 2, &[("plan.md", b"# Agent\n")]).await.unwrap();
    edit(&hub, id, 3, "# Edited again\n").await;
    assert_eq!(publish(&hub, maker, id, 1, &[("plan.md", b"late")]).await, Err("artifact_changed"));
    assert_eq!(publish(&hub, maker, id, 9, &[("plan.md", b"late")]).await, Err("artifact_changed"));
    assert_eq!(text(&hub, id, 4).await, "# Edited again\n");
}

#[tokio::test]
async fn a_page_is_not_merged_as_if_it_was_text() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = made(&hub, maker, "index.html", "<b>one</b>").await;
    edit(&hub, id, 1, "<b>two</b>").await;
    edit(&hub, id, 2, "<b>three</b>").await;
    let answer = publish(&hub, maker, id, 1, &[("index.html", b"<i>one</i>")]).await;
    assert_eq!(answer, Err("artifact_changed"));
}

#[tokio::test]
async fn a_file_that_is_not_text_replaces_nothing() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = made(&hub, maker, "plan.md", OLD).await;
    edit(&hub, id, 1, "# One\n").await;
    edit(&hub, id, 2, "# Two\n").await;
    assert!(publish(&hub, maker, id, 1, &[("plan.md", b"\xff\xfe")]).await.is_err());
    assert_eq!(load(&hub, id).await.artifact.version, 3);
}
