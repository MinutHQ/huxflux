use crate::support::{activity, as_agent, end, hub, working_agent};
use huxflux_agents::{Activity, answer_question, open_questions};
use huxflux_kernel::{RequestId, TurnId};
use huxflux_policy::Caller;
use huxflux_protocol::{ANSWER, GiveAnswer, Outcome, TURN_ASKED, TURN_WITHDRAWN, TurnAsked, TurnWithdrawn};
use huxflux_testkit::{Hub, Runner};
use serde_json::json;

async fn ask(runner: &mut Runner, turn: TurnId) -> RequestId {
    let question = RequestId::generate();
    runner.say(TURN_ASKED, &TurnAsked { turn, question, content: json!({ "text": "Which one?" }) }).await;
    question
}

async fn answer(hub: &Hub, id: RequestId, text: &'static str) -> Result<(), &'static str> {
    let result = hub.write(move |tx| answer_question(tx, Caller::User, id, json!(text))).await;
    result.map_err(|error| error.code())
}

#[tokio::test]
async fn the_agent_waits_until_every_question_is_answered() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let (first, second) = (ask(&mut runner, turn).await, ask(&mut runner, turn).await);
    assert_eq!(hub.read(move |connection| open_questions(connection, agent)).await.len(), 2);
    let own = hub.write(move |tx| answer_question(tx, as_agent(agent), first, json!("a"))).await;
    assert_eq!(own.unwrap_err().code(), "user_only");

    assert_eq!(answer(&hub, first, "a").await, Ok(()));
    assert_eq!(answer(&hub, first, "a").await, Ok(()));
    assert_eq!(answer(&hub, first, "b").await, Err("already_answered"));
    assert_eq!(activity(&hub, agent).await, Activity::WaitingForUser);
    assert_eq!(answer(&hub, second, "b").await, Ok(()));
    assert_eq!(activity(&hub, agent).await, Activity::Working);
    for (question, text) in [(first, "a"), (second, "b")] {
        let (_, given) = runner.expect::<GiveAnswer>(ANSWER).await;
        assert_eq!(given, GiveAnswer { turn, question, answer: json!(text) });
    }
}

#[tokio::test]
async fn a_question_from_an_ended_turn_is_closed() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let question = ask(&mut runner, turn).await;
    end(&mut runner, turn, Outcome::Finished).await;
    assert_eq!(answer(&hub, question, "a").await, Err("turn_ended"));
    assert_eq!(hub.read(move |connection| open_questions(connection, agent)).await, []);
}

#[tokio::test]
async fn the_agent_can_take_its_question_back() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let (first, second) = (ask(&mut runner, turn).await, ask(&mut runner, turn).await);
    let withdraw = |question| TurnWithdrawn { turn, question };
    runner.say(TURN_WITHDRAWN, &withdraw(first)).await;
    assert_eq!(activity(&hub, agent).await, Activity::WaitingForUser);
    assert_eq!(answer(&hub, first, "a").await, Err("already_answered"));
    runner.say(TURN_WITHDRAWN, &withdraw(second)).await;
    runner.say(TURN_WITHDRAWN, &withdraw(second)).await;
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn an_answer_stays_when_the_agent_takes_the_question_back_too_late() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let question = ask(&mut runner, turn).await;
    assert_eq!(answer(&hub, question, "a").await, Ok(()));
    runner.say(TURN_WITHDRAWN, &TurnWithdrawn { turn, question }).await;
    assert_eq!(answer(&hub, question, "a").await, Ok(()), "still the same answer");
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

/// The machine would only refuse it later, when the user has gone and the agent still waits.
#[tokio::test]
async fn an_answer_has_to_fit_the_question() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let choices = json!([{ "optionId": "yes", "name": "Allow", "kind": "allow_once" }]);
    let permission = json!({ "kind": "permission", "choices": choices });
    let form = json!({ "kind": "form", "message": "Which color?" });
    for (content, wrong, right) in [
        (
            permission,
            [json!("yes"), json!({ "choice": "no" }), json!({ "content": {} })],
            json!({ "choice": "yes" }),
        ),
        (
            form.clone(),
            [json!("red"), json!({}), json!({ "content": "red" })],
            json!({ "content": { "color": "red" } }),
        ),
        (form, [json!(null), json!([]), json!({ "choice": "yes" })], json!({ "content": null })),
    ] {
        let question = RequestId::generate();
        runner.say(TURN_ASKED, &TurnAsked { turn, question, content }).await;
        let give = |answer| hub.write(move |tx| answer_question(tx, Caller::User, question, answer));
        for wrong in wrong {
            assert_eq!(
                give(wrong.clone()).await.map_err(|error| error.code()),
                Err("invalid_answer"),
                "{wrong}"
            );
            assert_eq!(activity(&hub, agent).await, Activity::WaitingForUser);
        }
        give(right).await.unwrap();
    }
}
