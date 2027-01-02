//! Chats that the user takes back before they are here, or after they failed.

use huxflux_importer::{ChatState, LeftOutChats, NewChats, import_chats, leave_out_chats};
use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_protocol::ChatPart;

use crate::{
    import_chats::{all, finished, from, pick, picked, read_by, serve, user, whole},
    support::World,
};

async fn leave_out(world: &World, which: LeftOutChats) -> Result<()> {
    world.hub.write(move |tx| leave_out_chats(tx, Caller::User, &which)).await
}

#[tokio::test]
async fn the_user_takes_back_what_waits_or_failed() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (stop, ended) = serve(&world);
    let import = pick(&world, vec![picked("done"), picked("failed")]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    read_by(&mut runner, &whole(vec![])).await;
    finished(&world).await;
    stop.cancel();
    ended.await.unwrap();
    let more = ["x", "y", "z"].map(picked).into();
    let more = NewChats { import: Some(import), ..from(world.machine, more) };
    world.hub.write(move |tx| import_chats(tx, Caller::User, more)).await.unwrap();
    let left =
        async || -> Vec<_> { world.hub.read(all).await.into_iter().map(|chat| chat.session).collect() };

    let session = |session: &str, harness: Option<&str>| LeftOutChats {
        session: Some(session.into()),
        harness: harness.map(Into::into),
        ..LeftOutChats::default()
    };
    for unclear in [LeftOutChats::default(), session("x", None)] {
        assert_eq!(leave_out(&world, unclear).await.unwrap_err().code(), "invalid_chats");
    }
    leave_out(&world, session("x", Some("claude"))).await.unwrap();
    assert_eq!(left().await, ["z", "y", "failed", "done"]);
    let all_of = LeftOutChats { import: Some(import), ..LeftOutChats::default() };
    let waiting = LeftOutChats { state: Some(ChatState::Waiting), ..all_of.clone() };
    leave_out(&world, waiting).await.unwrap();
    assert_eq!(left().await, ["failed", "done"]);
    leave_out(&world, all_of).await.unwrap();
    assert_eq!(left().await, ["done"], "what is here stays");
    let events = world.hub.events_about("import").await;
    assert_eq!(events.iter().filter(|kind| *kind == "import.chat_left_out").count(), 4);
}

#[tokio::test]
async fn one_taken_back_while_it_is_read_makes_nothing() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    pick(&world, vec![picked("a"), picked("b")]).await;
    let more = ChatPart { more: true, ..whole(vec![user("Hi")]) };
    read_by(&mut runner, &more).await;
    let one =
        LeftOutChats { session: Some("a".into()), harness: Some("claude".into()), ..LeftOutChats::default() };
    leave_out(&world, one).await.unwrap();
    for _ in 0..2 {
        read_by(&mut runner, &whole(vec![user("Hi")])).await;
    }
    let chats = finished(&world).await;
    assert_eq!((chats.len(), chats[0].session.as_str()), (1, "b"));
    assert_eq!(world.hub.read(huxflux_agents::agents).await.len(), 1);
}
