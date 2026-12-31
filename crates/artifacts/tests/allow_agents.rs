use crate::support::{User, guest, hub, maker, run};
use huxflux_artifacts::{Visitor, allow_agents, shared, shared_artifact};
use huxflux_commonartifacts::{Right, Rights};

#[tokio::test]
async fn agents_elsewhere_see_only_what_the_user_allows() {
    let hub = hub();
    let maker = maker(&hub).await;
    let (id, hidden) = (maker.page(&hub, "1").await.id, maker.page(&hub, "2").await.id);
    let read: Rights = [Right::Read].into_iter().collect();
    let (caller, rights) = (maker.caller(), read.clone());
    let refused = run(&hub, move |tx| allow_agents(tx, caller, id, &rights)).await;
    assert_eq!(refused, Err("user_only"), "an agent can't share it further");
    run(&hub, move |tx| allow_agents(tx, User, id, &read)).await.unwrap();

    let list = async |visitor: Visitor| {
        let found = hub.read(move |connection| shared(connection, &visitor, None, None)).await;
        found.items.into_iter().map(|item| item.id).collect::<Vec<_>>()
    };
    assert_eq!(list(guest()).await, [id.to_string()]);
    assert_eq!(list(Visitor::User).await.len(), 2);
    let found = hub.store.read(move |connection| shared_artifact(connection, &guest(), hidden)).await;
    assert_eq!(found.unwrap_err().code(), "artifact_not_found");
    let info = hub.read(move |connection| shared_artifact(connection, &guest(), id)).await;
    assert_eq!(info.access.agents, [Right::Read].into_iter().collect());
    assert_eq!(info.access.can, Rights::all());
}
