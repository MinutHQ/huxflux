#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_access::{Device, create_pairing_code};
use support::{an_agent, hub};

#[tokio::test]
async fn only_the_user_can_and_the_code_is_not_saved() {
    let hub = hub();
    let refused = hub.write(|tx| create_pairing_code(tx, an_agent(), Device::Machine)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    let code = hub.code(Device::Machine).await;
    let sql = "SELECT count(*), max(code_hash) FROM access_pairing_codes";
    let saved = hub.store.read(move |c| Ok(c.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))?));
    let (count, hash): (u32, String) = saved.await.unwrap();
    assert_eq!(count, 1);
    assert!(!hash.contains(&code.replace('-', "")));
}
