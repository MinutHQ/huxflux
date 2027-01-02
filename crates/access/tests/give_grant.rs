use crate::support::hub;
use huxflux_access::{ConnectPage, give_grant};

#[tokio::test]
async fn the_browser_goes_back_once_with_what_the_system_sent() {
    let hub = hub();
    let (id, page) = hub.asked().await;
    let early = page.clone();
    assert_eq!(hub.write(move |tx| give_grant(tx, &early)).await.unwrap(), None, "nobody allowed it");
    let code = hub.code_on(&page).await;
    hub.allowed(id, &code).await.unwrap();
    assert_eq!(hub.page(&page).await, ConnectPage::Allowed);
    let again = page.clone();
    let back = hub.write(move |tx| give_grant(tx, &again)).await.unwrap().unwrap();
    let pairs: Vec<_> = back.query_pairs().into_owned().collect();
    assert!(back.as_str().starts_with("https://agents.example/back?from=hub&code=huxflux_grant_"), "{back}");
    assert_eq!(pairs[2..], [("iss".into(), "https://hub.example".into()), ("state".into(), "a b&c".into())]);
    assert_eq!(hub.page(&page).await, ConnectPage::Over);
    assert_eq!(hub.write(move |tx| give_grant(tx, &page)).await.unwrap(), None);
}
