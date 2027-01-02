use huxflux_kernel::{Account, AccountId};
use huxflux_machines::{AccountPlace, check_account, remove_account, set_default_account};
use huxflux_policy::Caller;

use crate::accounts::{agent, with_harnesses};

#[tokio::test]
async fn it_is_forgotten_and_nothing_takes_its_place() {
    let (hub, machine) = with_harnesses().await;
    let id = hub.add(machine, "Work").await.unwrap();
    let work = Account::Added(id);
    let check = move |connection: &rusqlite::Connection| check_account(connection, machine, "claude", work);
    hub.store.read(check).await.unwrap();
    let everywhere = AccountPlace::default();
    hub.write(move |tx| {
        set_default_account(tx, Caller::User, (machine, "claude"), AccountPlace::default(), Some(work))
    })
    .await
    .unwrap();

    let refused = hub.write(move |tx| remove_account(tx, agent(), machine, id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(hub.default(machine, everywhere).await, work);
    hub.write(move |tx| remove_account(tx, Caller::User, machine, id)).await.unwrap();
    assert_eq!(hub.named(machine).await.len(), 1);
    assert_eq!(hub.default(machine, everywhere).await, Account::First);
    assert_eq!(hub.store.read(check).await.unwrap_err().code(), "account_removed");

    for id in [id, AccountId::generate()] {
        let again = hub.write(move |tx| remove_account(tx, Caller::User, machine, id)).await;
        assert_eq!(again.unwrap_err().code(), "account_not_found");
    }
}
