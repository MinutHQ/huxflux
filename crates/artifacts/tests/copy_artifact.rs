use crate::support::{User, hub, load, maker, run};
use huxflux_artifacts::{
    Copied, Gift, GivenTo, Origin, Receiver, allow_agents, artifact, copy_artifact, drop_copy, give_artifact,
    keep_copy,
};
use huxflux_commonartifacts::{By, Rights};
use serde_json::Value;

#[tokio::test]
async fn a_copy_stays_and_keeps_the_rules_of_its_first_home() {
    let hub = hub();
    let maker = maker(&hub).await;
    let manifest = crate::support::package(&hub, "1", Value::Null).await;
    let copied = Copied { artifact: None, manifest, by: By::default(), agents: Rights::default() };
    let theirs = run(&hub, move |tx| keep_copy(tx, copied)).await.unwrap().id;
    let caller = maker.caller();
    assert_eq!(run(&hub, move |tx| copy_artifact(tx, caller, theirs)).await, Err("user_only"));
    let copy = run(&hub, move |tx| copy_artifact(tx, User, theirs)).await.unwrap().id;
    run(&hub, move |tx| drop_copy(tx, theirs)).await.unwrap();
    assert_eq!(load(&hub, copy).await.artifact.origin, Origin::Received);

    let to = GivenTo { receiver: Receiver::Agent(maker.agent), gift: Gift::Read };
    run(&hub, move |tx| give_artifact(tx, User, copy, to)).await.unwrap();
    run(&hub, move |tx| allow_agents(tx, User, copy, &Rights::all())).await.unwrap();
    let seen = hub.store.read(move |connection| artifact(connection, caller, copy)).await;
    assert_eq!(seen.unwrap_err().code(), "artifact_not_found", "copying doesn't make it free");
}
