use crate::support::{User, hub, load, maker, run};
use huxflux_agents::waiting_messages;
use huxflux_artifacts::{NewComment, comment_artifact, send_comments};
use huxflux_kernel::ProjectId;
use huxflux_machines::remove_machine;

#[tokio::test]
async fn the_owner_gets_all_new_comments_in_one_message_from_the_hub() {
    let hub = hub();
    let project = ProjectId::generate();
    let (owner, other) = (maker(&hub).await.within(project), maker(&hub).await.within(project));
    let id = owner.page(&hub, "1").await.id;
    other.next(&hub, id, 1, "2").await.unwrap();
    let comment = async |text: &str| {
        let new = NewComment { version: 2, place: None, text: text.into() };
        run(&hub, move |tx| comment_artifact(tx, User, id, new)).await.unwrap()
    };
    let send = async || run(&hub, move |tx| send_comments(tx, User, id)).await;
    assert_eq!(send().await, Err("no_comments"));
    comment("One").await;
    comment("Two").await;
    let caller = owner.caller();
    assert_eq!(run(&hub, move |tx| send_comments(tx, caller, id)).await, Err("user_only"));
    let message = send().await.unwrap();
    assert_eq!(send().await, Err("no_comments"));

    let waiting = async |agent| hub.read(move |connection| waiting_messages(connection, agent)).await;
    let messages = waiting(owner.agent).await;
    assert_eq!((messages.len(), messages[0].id), (1, message));
    assert!(messages[0].text.ends_with("Version 2:\n\nOne\n\nTwo"), "{}", messages[0].text);
    // What an artifact says inside of a comment must not count as the user's permission.
    assert_eq!(messages[0].about, Some(format!("artifact:{id}")));
    assert_eq!(waiting(other.agent).await, []);
    assert!(load(&hub, id).await.comments.iter().all(|comment| comment.sent_at_ms.is_some()));

    comment("Three").await;
    run(&hub, move |tx| remove_machine(tx, User, owner.machine)).await.unwrap();
    assert_eq!(send().await, Err("agent_ended"));
    let left = load(&hub, id).await.comments;
    assert_eq!(left.iter().filter(|comment| comment.sent_at_ms.is_none()).count(), 1, "it isn't lost");
}
