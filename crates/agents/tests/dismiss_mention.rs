use crate::support::{as_agent, bot_rights, create, finish_next, hub, linked_bot, prepare, tell};
use huxflux_agents::{dismiss_mention, open_mentions};
use huxflux_policy::Caller;
use huxflux_protocol::Tag;

#[tokio::test]
async fn the_user_leaves_a_tag_without_an_answer() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let me = Caller::Outside(linked_bot(&hub, "Helper", bot_rights(machine)).await);
    let agent = create(&hub, me, machine).await;
    prepare(&mut runner).await;
    tell(&hub, me, agent, "begin", vec![]).await.unwrap();
    finish_next(&mut runner, "done").await;
    let one = tell(&hub, me, agent, "one?", vec![Tag::User {}]).await.unwrap();
    tell(&hub, me, agent, "two?", vec![Tag::User {}]).await.unwrap();
    for other in [me, as_agent(agent)] {
        let error = hub.write(move |tx| dismiss_mention(tx, other, one)).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
    }
    hub.write(move |tx| dismiss_mention(tx, Caller::User, one)).await.unwrap();
    let left = hub.read(open_mentions).await;
    assert_eq!(left.iter().map(|mention| mention.text.as_str()).collect::<Vec<_>>(), ["two?"]);
}
