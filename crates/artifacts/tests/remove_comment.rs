use crate::support::{User, hub, load, maker, run};
use huxflux_artifacts::{NewComment, comment_artifact, remove_comment, send_comments};

#[tokio::test]
async fn a_comment_can_go_until_the_agent_has_it() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = maker.page(&hub, "1").await.id;
    let comment = async || {
        let new = NewComment { version: 1, place: None, text: "a".into() };
        run(&hub, move |tx| comment_artifact(tx, User, id, new)).await.unwrap()
    };
    let (one, two, caller) = (comment().await, comment().await, maker.caller());
    assert_eq!(run(&hub, move |tx| remove_comment(tx, caller, one)).await, Err("user_only"));
    run(&hub, move |tx| remove_comment(tx, User, one)).await.unwrap();
    assert_eq!(load(&hub, id).await.comments.iter().map(|left| left.id).collect::<Vec<_>>(), [two]);
    run(&hub, move |tx| send_comments(tx, User, id)).await.unwrap();
    for gone in [one, two] {
        assert_eq!(run(&hub, move |tx| remove_comment(tx, User, gone)).await, Err("comment_not_found"));
    }
    assert_eq!(load(&hub, id).await.comments.len(), 1);
}
