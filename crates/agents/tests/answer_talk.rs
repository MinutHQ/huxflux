use crate::support::{
    as_agent, bot_rights, create, finish_next, hub, linked_bot, message_state, prepare, tell,
};
use huxflux_agents::{answer_talk, held_talks};
use huxflux_kernel::{AgentId, EntryId};
use huxflux_policy::Caller;
use huxflux_testkit::{Hub, Runner};

async fn held(hub: &Hub) -> (Caller, AgentId, Runner, EntryId) {
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let me = Caller::Outside(linked_bot(hub, "Helper", bot_rights(machine)).await);
    let agent = create(hub, me, machine).await;
    prepare(&mut runner).await;
    for _ in 0..5 {
        tell(hub, me, agent, "more", vec![]).await.unwrap();
        finish_next(&mut runner, "done").await;
    }
    let held = tell(hub, me, agent, "even more", vec![]).await.unwrap();
    (me, agent, runner, held)
}

#[tokio::test]
async fn only_the_user_lets_them_go_on() {
    let hub = hub();
    let (me, agent, mut runner, held) = held(&hub).await;
    for other in [me, as_agent(agent)] {
        let error = hub.write(move |tx| answer_talk(tx, other, agent, true)).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
    }
    hub.write(move |tx| answer_talk(tx, Caller::User, agent, true)).await.unwrap();
    finish_next(&mut runner, "done").await;
    assert_eq!(message_state(&hub, held).await, "delivered");
}

#[tokio::test]
async fn after_a_stop_the_next_message_waits_again() {
    let hub = hub();
    let (me, agent, _runner, held) = held(&hub).await;
    hub.write(move |tx| answer_talk(tx, Caller::User, agent, false)).await.unwrap();
    assert_eq!(message_state(&hub, held).await, "cancelled");
    assert_eq!(hub.read(held_talks).await.len(), 0);
    let next = tell(&hub, me, agent, "please", vec![]).await.unwrap();
    assert_eq!(hub.read(held_talks).await[0].entry, next);
}
