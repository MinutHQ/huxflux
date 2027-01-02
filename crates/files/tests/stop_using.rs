use huxflux_files::stop_using;

use crate::support::{DAY_MS, hub};

#[tokio::test]
async fn a_file_goes_a_day_after_its_last_use_ended() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"hello").await;
    hub.keep(hash, "one").await.unwrap();
    hub.keep(hash, "two").await.unwrap();
    hub.inner.write(|tx| stop_using(tx, "one")).await.unwrap();
    hub.clean(2 * DAY_MS).await;
    assert_eq!(hub.get(&hub.user, hash).await.0, 200, "the other one still needs it");

    let old = "UPDATE files SET touched_at_ms = 0";
    hub.inner.write(|tx| Ok(tx.connection().execute(old, [])?)).await.unwrap();
    hub.inner.write(|tx| stop_using(tx, "two")).await.unwrap();
    hub.clean(DAY_MS / 2).await;
    assert_eq!(hub.get(&hub.user, hash).await.0, 200, "someone may want to use it again");
    hub.clean(2 * DAY_MS).await;
    assert_eq!(hub.get(&hub.user, hash).await.0, 404);
}
