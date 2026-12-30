use crate::support::{User, hub, load, maker, run};
use huxflux_artifacts::{NewComment, Place, artifact, comment_artifact};

#[tokio::test]
async fn a_comment_stays_with_its_version_and_waits() {
    let hub = hub();
    let maker = maker(&hub).await;
    let page = maker.page(&hub, "1").await;
    maker.next(&hub, page.id, 1, "2").await.unwrap();
    let id = page.id;
    let place = Some(Place::Quote { text: "Total".into() });
    let new = move |version| NewComment { version, place: place.clone(), text: " Wrong ".into() };
    let first = new(1);
    run(&hub, move |tx| comment_artifact(tx, User, id, first)).await.unwrap();
    for version in [0, 3] {
        let wrong = new(version);
        let refused = run(&hub, move |tx| comment_artifact(tx, User, id, wrong)).await;
        assert_eq!(refused, Err("version_not_found"));
    }
    let (caller, own) = (maker.caller(), new(1));
    assert_eq!(run(&hub, move |tx| comment_artifact(tx, caller, id, own)).await, Err("user_only"));

    let comments = load(&hub, id).await.comments;
    assert_eq!((comments.len(), comments[0].version, comments[0].text.as_str()), (1, 1, "Wrong"));
    assert_eq!((comments[0].place.clone(), comments[0].sent_at_ms), (new(1).place, None));
    let seen = hub.read(move |connection| artifact(connection, caller, id)).await;
    assert_eq!(seen.comments, [], "the agent waits until they are sent");
    assert_eq!(hub.events_about(&format!("artifact:{id}")).await.last().unwrap(), "artifact.commented");

    for _ in 1..100 {
        let more = new(2);
        run(&hub, move |tx| comment_artifact(tx, User, id, more)).await.unwrap();
    }
    let more = new(2);
    assert_eq!(run(&hub, move |tx| comment_artifact(tx, User, id, more)).await, Err("too_many_comments"));
}
