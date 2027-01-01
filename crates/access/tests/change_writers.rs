use crate::support::{an_agent, hub, linked, person, some_rights};
use huxflux_access::{Writers, add_connection, change_writers, writer};
use huxflux_policy::Caller;

#[tokio::test]
async fn a_choice_counts_at_once() {
    let hub = hub();
    let (_, bot, _) = linked(&hub, Writers::Me {}).await;
    let may = |id: &'static str| {
        let read = hub.store.read(move |connection| writer(connection, bot, Some(person(id))));
        async move { read.await.map_err(|error| error.code()) }
    };
    assert_eq!(may("kim").await, Err("writer_not_allowed"));
    let choose = |writers| hub.write(move |tx| change_writers(tx, Caller::User, bot, writers));
    choose(Writers::People { people: vec![person("kim")] }).await.unwrap();
    assert_eq!(may("kim").await, Ok(Some(person("kim"))));
    choose(Writers::Everyone { except: vec![person("kim")] }).await.unwrap();
    assert_eq!(
        (may("kim").await, may("robin").await),
        (Err("writer_not_allowed"), Ok(Some(person("robin"))))
    );
    assert_eq!(may("me").await, Ok(None), "the user is no guest");
}

#[tokio::test]
async fn nobody_else_invites_people() {
    let hub = hub();
    let (_, bot, _) = linked(&hub, Writers::Me {}).await;
    let (key, _) = hub.write(|tx| add_connection(tx, Caller::User, "planner", some_rights())).await.unwrap();
    for (caller, id, expected) in [
        (Caller::Outside(bot), bot, "user_only"),
        (an_agent(), bot, "user_only"),
        (Caller::User, key, "not_linked"),
    ] {
        let all = Writers::Everyone { except: Vec::new() };
        let refused = hub.write(move |tx| change_writers(tx, caller, id, all)).await;
        assert_eq!(refused.unwrap_err().code(), expected);
    }
}
