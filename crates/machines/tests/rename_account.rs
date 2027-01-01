use huxflux_kernel::{Account, AccountId};
use huxflux_machines::rename_account;
use huxflux_policy::Caller;

use crate::accounts::{agent, with_harnesses};

#[tokio::test]
async fn every_account_can_have_another_name() {
    let (hub, machine) = with_harnesses().await;
    let work = Account::Added(hub.add(machine, "Work").await.unwrap());
    for (account, name) in [(Account::First, "Private"), (work, "Main"), (work, "MAIN")] {
        hub.write(move |tx| rename_account(tx, Caller::User, machine, ("claude", account), name))
            .await
            .unwrap();
    }
    assert_eq!(hub.named(machine).await, [(Account::First, "Private".into()), (work, "MAIN".into())]);
}

#[tokio::test]
async fn only_the_user_can_and_names_stay_different() {
    let (hub, machine) = with_harnesses().await;
    let work = Account::Added(hub.add(machine, "Work").await.unwrap());
    let other = Account::Added(AccountId::generate());
    let cases = [
        (Caller::User, "claude", Account::First, "WORK", "name_taken"),
        (Caller::User, "claude", other, "New", "account_not_found"),
        (Caller::User, "amp", work, "New", "account_not_found"),
        (Caller::User, "unknown", Account::First, "New", "account_not_found"),
        (agent(), "claude", work, "New", "user_only"),
    ];
    for (caller, harness, account, name, code) in cases {
        let refused =
            hub.write(move |tx| rename_account(tx, caller, machine, (harness, account), name)).await;
        assert_eq!(refused.unwrap_err().code(), code);
    }
}
