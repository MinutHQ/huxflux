use crate::support::{hub, linked};
use huxflux_access::{Writers, check_not_muted, connections, mute_connection};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;

#[tokio::test]
async fn it_is_muted_in_one_chat_or_everywhere() {
    let hub = hub();
    let (_, bot, _) = linked(&hub, Writers::Me {}).await;
    let (here, there) = (AgentId::generate(), AgentId::generate());
    let mute = |chat, muted| hub.write(move |tx| mute_connection(tx, Caller::User, bot, chat, muted));
    let writes = || {
        hub.store.read(move |connection| {
            let may = |chat| check_not_muted(connection, bot, chat).is_ok();
            Ok([may(Some(here)), may(Some(there)), may(None)])
        })
    };
    mute(Some(here), true).await.unwrap();
    assert_eq!(writes().await.unwrap(), [false, true, true]);
    mute(None, true).await.unwrap();
    assert_eq!(writes().await.unwrap(), [false; 3]);
    let shown = hub.store.read(connections).await.unwrap();
    assert!(shown[0].muted && shown[0].muted_in == [here]);
    mute(None, false).await.unwrap();
    assert_eq!(writes().await.unwrap(), [false, true, true]);
    mute(Some(here), false).await.unwrap();
    assert_eq!(writes().await.unwrap(), [true; 3]);
}

#[tokio::test]
async fn it_can_not_unmute_itself() {
    let hub = hub();
    let (_, bot, _) = linked(&hub, Writers::Me {}).await;
    let refused = hub.write(move |tx| mute_connection(tx, Caller::Outside(bot), bot, None, false)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}
