use std::time::Duration;

use crate::support::{connect::asking, hub};
use huxflux_access::{ConnectPage, ask_to_connect, decline_connect, end_connect_requests, next_connect_end};
use huxflux_policy::Caller;

#[tokio::test]
async fn strangers_cannot_fill_the_list_and_each_ends_after_minutes() {
    let hub = hub();
    let (id, page) = hub.asked().await;
    let code = hub.code_on(&page).await;
    for _ in 0..4 {
        hub.asked().await;
    }
    let many = hub.write(|tx| ask_to_connect(tx, &asking(None))).await.unwrap_err();
    assert_eq!(many.code(), "too_many_connect_requests");
    hub.write(move |tx| decline_connect(tx, Caller::User, id)).await.unwrap();
    let many = hub.write(|tx| ask_to_connect(tx, &asking(None))).await.unwrap_err();
    assert_eq!(many.code(), "too_many_connect_requests", "or they could ask again and again");

    hub.store.clock.advance(Duration::from_mins(5));
    assert_eq!(hub.page(&page).await, ConnectPage::Over);
    assert_eq!(hub.allowed(id, &code).await.unwrap_err().code(), "connect_request_not_found");
    assert!(hub.store.read(next_connect_end).await.unwrap().is_some());
    assert_eq!(hub.write(end_connect_requests).await.unwrap().len(), 5);
    assert_eq!((hub.waiting().await, hub.store.read(next_connect_end).await.unwrap()), (0, None));
    hub.asked().await;
}

#[tokio::test]
async fn nobody_else_learns_the_code() {
    let hub = hub();
    let (_, page) = hub.asked().await;
    let code = hub.code_on(&page).await;
    let told = hub.store.read(|connection| {
        Ok(connection
            .query_row("SELECT group_concat(data) FROM events", [], |row| row.get::<_, String>(0))?)
    });
    let told = told.await.unwrap();
    assert!(told.contains("Helper") && !told.contains(&code) && !told.contains(&page), "{told}");
}
