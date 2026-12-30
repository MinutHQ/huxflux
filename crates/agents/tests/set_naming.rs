use crate::support::hub;
use huxflux_agents::{NamedBy, Naming, naming, set_naming};
use huxflux_policy::Caller;

#[tokio::test]
async fn what_is_left_out_gets_its_default() {
    let hub = hub();
    assert_eq!(hub.read(naming).await, Naming::default());
    let new: Naming =
        serde_json::from_str(r#"{ "model": " tiny ", "harness": "", "line_prefix": "me" }"#).unwrap();
    hub.write(move |tx| set_naming(tx, Caller::User, new)).await.unwrap();
    let saved = hub.read(naming).await;
    let expected = Naming { model: Some("tiny".into()), line_prefix: "me/".into(), ..Naming::default() };
    assert_eq!((saved.by, &saved), (NamedBy::Model, &expected));
    let wrong = Naming { line_prefix: "a b".into(), ..Naming::default() };
    let refused = hub.write(move |tx| set_naming(tx, Caller::User, wrong)).await;
    assert_eq!(refused.unwrap_err().code(), "invalid_prefix");
    assert_eq!(hub.read(naming).await, expected);
    assert_eq!(hub.events_about("naming").await, ["naming.changed"]);
}
