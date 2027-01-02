use crate::support::{Maker, hub, load, maker, pushed, run, titled, uses};
use huxflux_artifacts::{Edited, Published, manifest, save_edited, text_of, to_edit};
use huxflux_commonartifacts::{By, Person};
use huxflux_kernel::{ArtifactId, FileHash};
use huxflux_testkit::Hub;
use serde_json::json;

fn by(name: &str) -> By {
    let person = Person { id: name.into(), name: name.into(), avatar: None };
    By { person: Some(person), agent: None }
}

async fn edit(hub: &Hub, id: ArtifactId, base: u32, text: &str) -> Result<Published, &'static str> {
    let edited = Edited { artifact: id, base, content: text.into(), by: vec![by("Ada"), by("Grace")] };
    let files = hub.files.clone();
    run(hub, move |tx| save_edited(tx, &files, edited)).await
}

async fn plan(hub: &Hub, maker: Maker) -> ArtifactId {
    let files = maker.send(hub, &[("plan.md", b"one"), ("a.png", b"\x89PNG\r\n\x1a\n")]).await;
    maker.publish(hub, huxflux_artifacts::NewVersion { files, ..titled("Plan") }).await.unwrap().id
}

#[tokio::test]
async fn what_people_wrote_is_the_next_version_with_everyone_who_took_part() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = plan(&hub, maker).await;
    let saved = edit(&hub, id, 1, "two").await.unwrap();
    assert_eq!((saved.version, saved.is_new), (2, true));
    let details = load(&hub, id).await;
    let version = &details.versions[1];
    assert_eq!((version.made_by, version.edited_by.clone()), (None, vec![by("Ada"), by("Grace")]));
    assert_eq!(details.artifact.agent, Some(maker.agent), "it still belongs to who made it");
    let (new, _) = hub.read(move |connection| manifest(connection, id, 2)).await;
    assert_eq!(new.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["plan.md", "a.png"]);
    assert_eq!(text_of(&hub.files, &new, 100).unwrap(), "two");
    let events = hub.events_about(&format!("artifact:{id}")).await;
    assert_eq!(events, ["artifact.created", "artifact.versioned"]);
}

#[tokio::test]
async fn the_same_text_and_an_old_version_make_no_new_one() {
    let hub = hub();
    let id = plan(&hub, maker(&hub).await).await;
    assert!(!edit(&hub, id, 1, "one").await.unwrap().is_new);
    edit(&hub, id, 1, "two").await.unwrap();
    assert_eq!(edit(&hub, id, 1, "lost").await, Err("artifact_changed"));
    assert_eq!(uses(&hub, FileHash::of(b"lost")).await, 0);
    assert_eq!(load(&hub, id).await.versions.len(), 2);
}

#[tokio::test]
async fn agents_still_get_what_they_made_after_people_edited_it() {
    let hub = hub();
    let maker = maker(&hub).await;
    let page = maker.page(&hub, "one").await;
    edit(&hub, page.id, 1, "two").await.unwrap();
    assert_eq!(maker.next(&hub, page.id, 2, "three").await.unwrap().version, 3);
}

#[tokio::test]
async fn what_another_system_made_stays_from_elsewhere() {
    let hub = hub();
    let id = pushed(&hub, "one", json!(null)).await;
    edit(&hub, id, 1, "two").await.unwrap();
    let own = maker(&hub).await;
    let page = own.page(&hub, "one").await;
    edit(&hub, page.id, 1, "two").await.unwrap();
    let foreign = |id: ArtifactId| {
        hub.read(move |connection| {
            let sql = "SELECT is_own FROM artifacts_versions WHERE artifact = ?1 AND number = 2";
            Ok(connection.query_row(sql, [id.to_string()], |row| row.get::<_, bool>(0))?)
        })
    };
    assert_eq!((foreign(id).await, foreign(page.id).await), (false, true));
}

#[tokio::test]
async fn only_text_that_is_small_enough_can_be_edited() {
    let hub = hub();
    let maker = maker(&hub).await;
    let files = maker.send(&hub, &[("a.png", b"\x89PNG\r\n\x1a\n\xff")]).await;
    let picture = maker.publish(&hub, huxflux_artifacts::NewVersion { files, ..titled("Picture") }).await;
    let id = picture.unwrap().id;
    let (_, picture) = run(&hub, move |tx| to_edit(tx, id)).await.unwrap();
    assert_eq!(text_of(&hub.files, &picture, 100).unwrap_err().code(), "not_text");
    assert_eq!(text_of(&hub.files, &picture, 3).unwrap_err().code(), "too_large_to_edit");
    let missing = ArtifactId::generate();
    assert_eq!(edit(&hub, missing, 1, "a").await, Err("artifact_not_found"));
}
