use crate::support::hub;
use huxflux_access::{ConnectPage, decline_connect, give_grant};
use huxflux_policy::Caller;

#[tokio::test]
async fn a_declined_one_tells_the_system_and_gives_nothing() {
    let hub = hub();
    let (id, page) = hub.asked().await;
    hub.write(move |tx| decline_connect(tx, Caller::User, id)).await.unwrap();
    assert_eq!(hub.waiting().await, 0);
    let ConnectPage::Declined(back) = hub.page(&page).await else { panic!("declined") };
    assert!(back.query().unwrap().contains("error=access_denied"), "{back}");
    assert_eq!(hub.write(move |tx| give_grant(tx, &page)).await.unwrap(), None);
    assert_eq!(hub.allowed(id, "").await.unwrap_err().code(), "connect_request_not_found");
}
