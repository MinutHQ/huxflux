//! Questions that a machine answers at once.

use std::time::Duration;

use huxflux_kernel::{Error, SpoolId};
use huxflux_protocol::{Failure, HubMessage, LiveAnswer, LiveQuestion, RunnerMessage};
use serde_json::{Value, json};

use crate::support::{Hub, Link, event, hub};

const LONG: Duration = Duration::from_secs(5);

async fn question(link: &mut Link) -> LiveQuestion {
    match link.hear().await {
        HubMessage::Ask(question) => question,
        other => panic!("not a question: {other:?}"),
    }
}

fn answer(id: u64, data: Value) -> RunnerMessage {
    RunnerMessage::Answer(LiveAnswer { id, data, failure: None })
}

async fn connected(hub: &Hub) -> (huxflux_kernel::MachineId, Link) {
    let machine = hub.pair("laptop").await.0;
    (machine, hub.connect(machine, SpoolId::generate(), 0).await.0)
}

fn code(result: Result<Value, Error>) -> &'static str {
    result.expect_err("it should fail").code()
}

#[tokio::test]
async fn everyone_gets_the_answer_to_their_own_question() {
    let hub = hub();
    let (machine, mut link) = connected(&hub).await;
    let ask = async |content: u64| hub.live.ask::<u64>(machine, "double", &content, LONG).await.unwrap();
    let machine_side = async {
        let (one, two) = (question(&mut link).await, question(&mut link).await);
        assert_eq!((one.kind.as_str(), one.id == two.id), ("double", false));
        // In another order, with something else in between.
        for question in [two, one] {
            link.say(answer(question.id, json!(question.data.as_u64().unwrap() * 2))).await;
            link.say(answer(999, json!("nobody asked"))).await;
        }
        link.say(event(1, "test.event")).await;
        assert!(matches!(link.hear().await, HubMessage::Ack { last_event: 1 }));
    };
    let (first, second, ()) = tokio::join!(ask(4), ask(5), machine_side);
    assert_eq!((first, second), (8, 10));
}

#[tokio::test]
async fn a_failure_keeps_its_code_only_if_clients_know_it() {
    let hub = hub();
    let (machine, mut link) = connected(&hub).await;
    for (said, expected) in [("file_missing", "file_missing"), ("surprise", "machine_failed")] {
        let machine_side = async {
            let id = question(&mut link).await.id;
            let failure = Some(Failure { code: said.into(), message: "No.".into() });
            link.say(RunnerMessage::Answer(LiveAnswer { id, data: Value::Null, failure })).await;
        };
        let (asked, ()) = tokio::join!(hub.live.ask::<Value>(machine, "x", &(), LONG), machine_side);
        let error = asked.unwrap_err();
        assert_eq!((error.code(), error.message()), (expected, "No."));
    }
}

#[tokio::test]
async fn nobody_waits_for_a_machine_that_is_gone() {
    let hub = hub();
    let machine = hub.pair("laptop").await.0;
    assert_eq!(code(hub.live.ask(machine, "x", &(), LONG).await), "machine_not_connected");

    let mut link = hub.connect(machine, SpoolId::generate(), 0).await.0;
    let live = hub.live.clone();
    let waiting = tokio::spawn(async move { live.ask::<Value>(machine, "x", &(), LONG).await });
    question(&mut link).await;
    drop(link);
    assert_eq!(code(waiting.await.unwrap()), "machine_not_connected");
    assert_eq!(code(hub.live.ask(machine, "x", &(), LONG).await), "machine_not_connected");
}

/// The old connection ends later than the new one begins.
#[tokio::test]
async fn a_new_connection_takes_the_questions_over() {
    let hub = hub();
    let machine = hub.pair("laptop").await.0;
    let spool = SpoolId::generate();
    let old = hub.connect(machine, spool, 0).await.0;
    let mut new = hub.connect(machine, spool, 0).await.0;
    old.ended().await.unwrap();
    let machine_side = async {
        let id = question(&mut new).await.id;
        new.say(answer(id, json!("new"))).await;
    };
    let (asked, ()) = tokio::join!(hub.live.ask::<String>(machine, "x", &(), LONG), machine_side);
    assert_eq!(asked.unwrap(), "new");
}

#[tokio::test]
async fn a_slow_answer_is_not_waited_for_forever() {
    let hub = hub();
    let (machine, mut link) = connected(&hub).await;
    let short = Duration::from_millis(20);
    assert_eq!(code(hub.live.ask(machine, "x", &(), short).await), "machine_too_slow");
    let late = question(&mut link).await.id;
    let machine_side = async {
        link.say(answer(late, json!("late"))).await;
        let id = question(&mut link).await.id;
        link.say(answer(id, json!("in time"))).await;
    };
    let (asked, ()) = tokio::join!(hub.live.ask::<String>(machine, "x", &(), LONG), machine_side);
    assert_eq!(asked.unwrap(), "in time");
}
