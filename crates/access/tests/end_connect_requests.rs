use std::time::Duration;

use crate::support::hub;
use huxflux_access::{connections, end_connect_requests};

#[tokio::test]
async fn a_connection_whose_system_never_comes_back_is_gone_again() {
    let hub = hub();
    let (id, page) = hub.asked().await;
    let code = hub.code_on(&page).await;
    hub.allowed(id, &code).await.unwrap();
    assert!(hub.write(end_connect_requests).await.unwrap().is_empty(), "it still has a minute");
    hub.store.clock.advance(Duration::from_mins(1));
    assert_eq!(hub.write(end_connect_requests).await.unwrap(), [id]);
    assert_eq!(hub.store.read(connections).await.unwrap(), []);
}
