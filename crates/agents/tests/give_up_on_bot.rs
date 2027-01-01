use crate::support::{bot_rights, hub, linked_bot, load, open, ready_agent, said, talk, tell};
use huxflux_agents::{give_up_on_bot, waiting_for_bots};
use huxflux_policy::Caller;
use huxflux_protocol::Tag;

#[tokio::test]
async fn the_user_sees_that_a_bot_did_not_get_it() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let bot = linked_bot(&hub, "Helper", bot_rights(load(&hub, agent).await.machine)).await;
    talk(&hub, &mut runner, agent, "first").await;
    let entry = tell(&hub, Caller::User, agent, "Hi", vec![Tag::Bot { bot }]).await.unwrap();
    open(&hub, agent).await;
    for _ in 0..2 {
        hub.write(move |tx| give_up_on_bot(tx, bot, entry, "It is offline.")).await.unwrap();
    }
    let said = said(&hub, agent).await;
    let notice = "Helper didn't get this message or can't answer it. It is offline.";
    assert_eq!(said[said.len() - 2..], ["Hi", notice]);
    assert!(load(&hub, agent).await.reading.unread);
    assert_eq!(hub.read(waiting_for_bots).await.len(), 0);
}
