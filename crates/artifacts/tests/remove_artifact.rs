use crate::support::{User, hub, maker, run, titled, uses};
use huxflux_artifacts::{Filter, NewComment, NewVersion, artifacts, comment_artifact, remove_artifact};
use huxflux_kernel::FileHash;

#[tokio::test]
async fn everything_goes_with_it_except_what_others_need() {
    let hub = hub();
    let maker = maker(&hub).await;
    let page = maker.page(&hub, "shared").await;
    maker.next(&hub, page.id, 1, "own").await.unwrap();
    let id = page.id;
    let new = NewComment { version: 1, place: None, text: "a".into() };
    run(&hub, move |tx| comment_artifact(tx, User, id, new)).await.unwrap();
    let files = maker.send(&hub, &[("b.html", b"shared")]).await;
    let other = maker.publish(&hub, NewVersion { files, ..titled("Other") }).await.unwrap();
    assert_eq!((uses(&hub, FileHash::of(b"shared")).await, uses(&hub, FileHash::of(b"own")).await), (2, 1));

    let caller = maker.caller();
    assert_eq!(run(&hub, move |tx| remove_artifact(tx, caller, id)).await, Err("user_only"));
    run(&hub, move |tx| remove_artifact(tx, User, id)).await.unwrap();
    assert_eq!(run(&hub, move |tx| remove_artifact(tx, User, id)).await, Err("artifact_not_found"));
    assert_eq!((uses(&hub, FileHash::of(b"shared")).await, uses(&hub, FileHash::of(b"own")).await), (1, 0));
    let filter = Filter { limit: 9, ..Filter::default() };
    let left = hub.read(move |connection| artifacts(connection, User, filter)).await;
    assert_eq!(left.iter().map(|artifact| artifact.id).collect::<Vec<_>>(), [other.id]);
    let rest = "SELECT (SELECT count(*) FROM artifacts_versions) + (SELECT count(*) FROM artifacts_comments)";
    assert_eq!(
        hub.read(|connection| Ok(connection.query_row(rest, [], |row| row.get::<_, u32>(0))?)).await,
        1
    );
    assert_eq!(hub.events_about(&format!("artifact:{id}")).await.last().unwrap(), "artifact.removed");
    assert_eq!(maker.next(&hub, id, 2, "3").await, Err("artifact_not_found"));
    let next = maker
        .publish(&hub, NewVersion { files: maker.send(&hub, &[("c.html", b"c")]).await, ..titled("Third") });
    assert_eq!(next.await.unwrap().number, 3, "a number is never used again");
}
