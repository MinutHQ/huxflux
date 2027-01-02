use crate::support::{User, guest, hub, load, maker, pushed, run};
use huxflux_artifacts::{
    NewComment, Visitor, change_comment, comment_artifact, comment_from_elsewhere, delete_comment,
    send_comments, shared_artifact, shared_comments,
};
use huxflux_commonartifacts::{CommentChange, CommentInfo, Right};
use huxflux_kernel::ArtifactId;
use huxflux_testkit::Hub;
use serde_json::Value;

async fn comment(hub: &Hub, visitor: Visitor, id: ArtifactId, key: &'static str) -> CommentInfo {
    try_comment(hub, visitor, id, key).await.unwrap()
}

async fn try_comment(
    hub: &Hub,
    visitor: Visitor,
    id: ArtifactId,
    key: &'static str,
) -> Result<CommentInfo, &'static str> {
    let version = hub.read(move |connection| shared_artifact(connection, &Visitor::USER, id)).await.current;
    let new = huxflux_commonartifacts::NewComment { version, text: "Too red".into(), place: None };
    let add = move |tx: &mut huxflux_store::Tx<'_>| comment_from_elsewhere(tx, &visitor, id, new, key);
    run(hub, add).await.map(|(comment, _)| comment)
}

#[tokio::test]
async fn an_agent_changes_only_what_agents_wrote() {
    let hub = hub();
    let id = pushed(&hub, "1", Value::Null).await;
    let from_user = comment(&hub, Visitor::USER, id, "a").await;
    assert_eq!(comment(&hub, Visitor::USER, id, "a").await, from_user, "the answer was lost");
    let from_agent = comment(&hub, guest(), id, "b").await;
    assert_eq!(from_agent.by.to_string(), "Report, on behalf of The user");
    let change = async |visitor: Visitor, comment: &CommentInfo, text: Option<&str>, resolved| {
        let (comment, text) = (comment.id.clone(), text.map(ToOwned::to_owned));
        let change = CommentChange { text, resolved };
        let done = run(&hub, move |tx| change_comment(tx, &visitor, id, &comment, change)).await;
        done.map(|comment| (comment.text, comment.resolved))
    };
    assert_eq!(change(guest(), &from_user, Some("Good"), None).await, Err("not_allowed"));
    assert_eq!(change(guest(), &from_agent, Some("Good"), None).await, Ok(("Good".into(), false)));
    assert_eq!(change(guest(), &from_user, None, Some(true)).await, Ok(("Too red".into(), true)));
    let gone = from_user.id.clone();
    run(&hub, move |tx| delete_comment(tx, &Visitor::USER, id, &gone)).await.unwrap();
    let left = hub.read(move |connection| shared_comments(connection, &guest(), id)).await;
    assert_eq!(left.len(), 1);
    assert_eq!(change(Visitor::USER, &from_user, None, Some(true)).await, Err("comment_not_found"));
}

#[tokio::test]
async fn an_agent_that_may_only_read_does_not_comment() {
    let hub = hub();
    let id = pushed(&hub, "1", Value::Null).await;
    for (rights, expected) in [(vec![Right::Read], false), (vec![Right::Read, Right::Comment], true)] {
        let rights = rights.into_iter().collect();
        run(&hub, move |tx| huxflux_artifacts::allow_agents(tx, User, id, &rights)).await.unwrap();
        assert_eq!(try_comment(&hub, guest(), id, "a").await.is_ok(), expected);
    }
}

#[tokio::test]
async fn the_agent_that_made_it_hears_only_what_the_user_wrote() {
    let hub = hub();
    let id = maker(&hub).await.page(&hub, "1").await.id;
    let all = huxflux_commonartifacts::Rights::all();
    run(&hub, move |tx| huxflux_artifacts::allow_agents(tx, User, id, &all)).await.unwrap();
    comment(&hub, guest(), id, "a").await;
    let submit = async || run(&hub, move |tx| send_comments(tx, User, id)).await.map(drop);
    assert_eq!(submit().await, Err("no_comments"), "an agent elsewhere isn't the user");
    let new = NewComment { version: 1, place: None, text: "Here".into() };
    run(&hub, move |tx| comment_artifact(tx, User, id, new)).await.unwrap();
    submit().await.unwrap();
    let sent = load(&hub, id).await.comments;
    assert_eq!(sent.iter().map(|one| one.sent_at_ms.is_some()).collect::<Vec<_>>(), [false, true]);
}
