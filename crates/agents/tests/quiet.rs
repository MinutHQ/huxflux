//! Whether anybody works on a machine, which decides if a sandbox can be paused.

use std::time::Duration;

use huxflux_agents::{NewMessage, quiet_since, send_message};
use huxflux_kernel::{MachineId, RequestId, SandboxId};
use huxflux_policy::Caller;
use huxflux_protocol::{Outcome, START_TURN, StartTurn, TURN_ASKED, TurnAsked, TurnStarted};
use huxflux_sandboxes::sandboxes;
use huxflux_store::{Clock, Tx};
use huxflux_testkit::Hub;

use crate::support::{create, end, hub, hub_at, lead, load, ready_agent, say};

async fn quiet(hub: &Hub, machine: MachineId) -> Option<i64> {
    hub.read(move |connection| quiet_since(connection, machine)).await
}

#[tokio::test]
async fn a_machine_is_quiet_since_its_last_turn_ended() {
    let clock = Clock::stopped_at("2026-01-01T00:00:00Z".parse().unwrap());
    let hub = hub_at(clock.clone());
    let (agent, mut runner) = ready_agent(&hub).await;
    let machine = load(&hub, agent).await.machine;
    assert_eq!(quiet(&hub, machine).await, Some(0), "nobody has worked there yet");
    say(&hub, agent, "one").await;
    assert_eq!(quiet(&hub, machine).await, None);
    let (command, sent) = runner.expect::<StartTurn>(START_TURN).await;
    runner.done(command, &TurnStarted { session: None }).await;
    let content = serde_json::json!({ "text": "Which one?" });
    let asked = TurnAsked { turn: sent.turn, question: RequestId::generate(), content };
    runner.say(TURN_ASKED, &asked).await;
    assert_eq!(quiet(&hub, machine).await, None, "it waits for an answer, which a stop would lose");
    clock.advance(Duration::from_mins(3));
    end(&mut runner, sent.turn, Outcome::Finished).await;
    let ended = clock.now().as_millisecond();
    clock.advance(Duration::from_mins(3));
    assert_eq!(quiet(&hub, machine).await, Some(ended));
    assert_eq!(quiet(&hub, MachineId::generate()).await, Some(0));
}

/// So agents alone can't keep a sandbox awake for longer than its user chose.
#[tokio::test]
async fn only_words_of_the_user_give_a_paused_sandbox_its_full_time() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let lead = lead(&hub, leader).await;
    let worker = create(&hub, lead, machine).await;
    let id = SandboxId::generate().to_string();
    let paused = move |tx: &mut Tx<'_>| {
        let sql = "INSERT INTO sandboxes (id, machine, name, kind, image, is_wanted, stage, left_ms)
                   VALUES (?1, ?2, 'Box', 'none', 'image', 0, 'paused', 5)";
        Ok(tx.connection().execute(sql, [id, machine.to_string()])?)
    };
    hub.write(paused).await.unwrap();
    for (caller, left) in [(lead, Some(5)), (Caller::User, None)] {
        let new = NewMessage { text: "Go on.".into(), ..NewMessage::default() };
        hub.write(move |tx| send_message(tx, caller, worker, new)).await.unwrap();
        assert_eq!(hub.read(sandboxes).await[0].left_ms, left, "{caller:?}");
    }
}
