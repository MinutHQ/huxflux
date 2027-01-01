use crate::support::{World, connect, form, permission, rights};
use huxflux_access::Rights;
use huxflux_connections::{State, Voice, answer};
use huxflux_kernel::{ConnectionId, OutsideRequestId, RequestId};
use huxflux_protocol::{ANSWER, GiveAnswer};
use serde_json::{Value, json};

async fn give(
    world: &World,
    me: ConnectionId,
    id: OutsideRequestId,
    question: RequestId,
    content: Option<Value>,
) -> Result<(), &'static str> {
    world.run(move |tx| answer(tx, me, (id, question), content.as_ref(), &Voice::default())).await
}

#[tokio::test]
async fn a_question_is_answered_once_and_only_by_who_gave_the_work() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, form("Which one?")).await;
    let asking = world.load(id).await;
    assert_eq!((asking.state, asking.questions[0].text.as_str()), (State::InputRequired, "Which one?"));

    let content = json!({ "name": "blue" });
    let (other, _) = connect(&world.hub, rights(world.machine)).await;
    assert_eq!(give(&world, other, id, question, Some(content.clone())).await, Err("request_not_found"));
    assert_eq!(give(&world, world.me, id, question, Some(json!("blue"))).await, Err("invalid_answer"));
    give(&world, world.me, id, question, Some(content.clone())).await.unwrap();
    let (_, given) = world.runner.expect::<GiveAnswer>(ANSWER).await;
    assert_eq!((given.question, given.answer), (question, json!({ "content": content })));
    assert_eq!(world.state(id).await, State::Working);
    assert_eq!(give(&world, world.me, id, question, None).await, Err("question_not_found"));
}

#[tokio::test]
async fn a_permission_is_the_users_unless_the_user_passed_it_on() {
    let mut world = World::new().await;
    let (id, turn) = world.working("Go").await;
    let question = world.asks(turn, permission()).await;
    let waiting = world.load(id).await;
    assert_eq!((waiting.state, waiting.told.needs_user), (State::Working, true));
    assert!(waiting.questions.is_empty(), "it doesn't even see the question");
    let yes = Some(json!({ "choice": "yes" }));
    assert_eq!(give(&world, world.me, id, question, yes.clone()).await, Err("question_not_found"));

    world.allow(Rights { answers_permissions: true, ..rights(world.machine) }).await;
    assert_eq!(world.state(id).await, State::InputRequired);
    let always = Some(json!({ "choice": "always" }));
    assert_eq!(give(&world, world.me, id, question, always).await, Err("only_once"));
    give(&world, world.me, id, question, yes).await.unwrap();
    let (_, given) = world.runner.expect::<GiveAnswer>(ANSWER).await;
    assert_eq!(given.answer, json!({ "choice": "yes" }));
}
