use crate::support::{World, form, permission, rights};
use huxflux_access::Rights;
use huxflux_connections::{Said, State, Voice, reply};
use huxflux_kernel::{OutsideRequestId, RequestId};
use huxflux_protocol::{ANSWER, GiveAnswer};
use serde_json::{Value, json};

async fn say(
    world: &World,
    id: OutsideRequestId,
    text: &'static str,
    data: Option<Value>,
    question: Option<RequestId>,
    key: &'static str,
) -> Result<(), &'static str> {
    let me = world.me;
    world
        .run(move |tx| {
            let said = Said { text, data: data.as_ref(), question, voice: &Voice::default() };
            reply(tx, me, id, &said, key)
        })
        .await
}

#[tokio::test]
async fn words_answer_a_question_or_add_to_the_work() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, form("Which one?")).await;
    say(&world, id, "blue", None, None, "1").await.unwrap();
    let (_, given) = world.runner.expect::<GiveAnswer>(ANSWER).await;
    assert_eq!((given.question, given.answer), (question, json!({ "content": { "name": "blue" } })));
    say(&world, id, "blue", None, None, "1").await.unwrap();
    assert_eq!(world.runner.pending().await, [], "it doesn't also become more to do");
    assert_eq!(say(&world, id, "red", None, None, "1").await, Err("key_reused"));
    say(&world, id, "And hurry", None, None, "2").await.unwrap();
    world.finish(turn, "Done").await;
    assert_eq!(world.state(id).await, State::Working);
    assert_eq!(say(&world, id, "blue", None, Some(question), "3").await, Err("question_not_found"));
}

#[tokio::test]
async fn a_larger_question_needs_data_and_a_permission_is_not_given_by_chance() {
    let mut world = World::new().await;
    world.allow(Rights { answers_permissions: true, ..rights(world.machine) }).await;
    let (id, turn) = world.working("Go").await;
    let schema = json!({ "type": "object", "properties": { "a": { "type": "string" }, "b": {} } });
    world.asks(turn, json!({ "kind": "form", "message": "Two", "schema": schema })).await;
    assert_eq!(say(&world, id, "blue", None, None, "1").await, Err("invalid_answer"));
    say(&world, id, "", Some(json!({ "a": "x" })), None, "1").await.unwrap();
    world.asks(turn, permission()).await;
    assert!(say(&world, id, "Sure, always", None, None, "2").await.is_err());
    assert_eq!(world.state(id).await, State::InputRequired);
    say(&world, id, "yes", None, None, "2").await.unwrap();
    assert_eq!(world.state(id).await, State::Working);
}
