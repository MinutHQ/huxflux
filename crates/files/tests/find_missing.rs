use huxflux_files::{Who, find_missing};
use huxflux_kernel::FileHash;

use crate::support::{DAY_MS, hub};

#[tokio::test]
async fn what_is_said_to_be_here_stays_for_another_day() {
    let hub = hub().await;
    let (here, missing) = (hub.upload(&hub.user, b"hello").await, FileHash::of(b"missing"));
    let old = "UPDATE files SET touched_at_ms = 0";
    hub.inner.write(|tx| Ok(tx.connection().execute(old, [])?)).await.unwrap();
    let asked = [here, missing, missing];
    let found = hub.inner.write(move |tx| find_missing(tx, Who::User, &asked)).await.unwrap();
    assert_eq!(found, [missing]);
    hub.clean(DAY_MS / 2).await;
    hub.keep(here, "msg").await.unwrap();
}
