use crate::support::{an_agent, hub, some_rights};
use huxflux_access::{allow_connect, connections, decline_connect};

#[tokio::test]
async fn only_the_user_allows_it_and_only_with_the_code_of_their_page() {
    let hub = hub();
    let (id, page) = hub.asked().await;
    let (_, other_page) = hub.asked().await;
    let (code, other) = (hub.code_on(&page).await, hub.code_on(&other_page).await);
    assert_eq!(code.len(), 4);
    assert_eq!(
        hub.allowed(id, &other).await.unwrap_err().code(),
        "wrong_code",
        "that is someone else's page"
    );
    assert_eq!(hub.allowed(id, "").await.unwrap_err().code(), "wrong_code");
    let typed = code.clone();
    let refused =
        hub.write(move |tx| allow_connect(tx, an_agent(), id, &typed, ("Helper", None, some_rights())));
    assert_eq!(refused.await.unwrap_err().code(), "user_only");
    let refused = hub.write(move |tx| decline_connect(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(hub.store.read(connections).await.unwrap(), []);

    let connection = hub.allowed(id, &format!(" {} ", code.to_lowercase())).await.unwrap();
    let all = hub.store.read(connections).await.unwrap();
    assert_eq!((all.len(), all[0].id, all[0].name.as_str()), (1, connection, "Helper"));
    assert_eq!(hub.allowed(id, &code).await.unwrap_err().code(), "connect_request_not_found", "only once");
    assert_eq!(hub.waiting().await, 1, "the other one still waits");
}
