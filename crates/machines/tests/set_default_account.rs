use huxflux_kernel::{Account, AccountId, ProjectId, RepositoryId};
use huxflux_machines::{AccountPlace, set_default_account};
use huxflux_policy::Caller;

use crate::accounts::{agent, with_harnesses};

#[tokio::test]
async fn the_closest_choice_counts() {
    let (hub, machine) = with_harnesses().await;
    let mut accounts = Vec::new();
    for name in ["One", "Two", "Three"] {
        accounts.push(Account::Added(hub.add(machine, name).await.unwrap()));
    }
    let (repository, project) = (Some(RepositoryId::generate()), Some(ProjectId::generate()));
    let everywhere = AccountPlace::default();
    let in_repository = AccountPlace { repository, project: None };
    let in_project = AccountPlace { repository: None, project };
    let here = AccountPlace { repository, project };
    let set = async |place, account| {
        hub.write(move |tx| set_default_account(tx, Caller::User, (machine, "claude"), place, account))
            .await
            .unwrap();
    };
    assert_eq!(hub.default(machine, here).await, Account::First);
    for (place, account) in [everywhere, in_repository, in_project].into_iter().zip(&accounts) {
        set(place, Some(*account)).await;
        assert_eq!(hub.default(machine, here).await, *account);
    }
    assert_eq!(hub.default(machine, in_repository).await, accounts[1]);
    assert_eq!(hub.default(machine, everywhere).await, accounts[0]);
    set(in_project, Some(Account::First)).await;
    assert_eq!(hub.default(machine, here).await, Account::First, "the first one can be a choice too");
    set(in_project, None).await;
    assert_eq!(hub.default(machine, here).await, accounts[1]);
}

#[tokio::test]
async fn only_the_user_chooses_and_only_what_is_there() {
    let (hub, machine) = with_harnesses().await;
    let work = Account::Added(hub.add(machine, "Work").await.unwrap());
    let place = AccountPlace::default();
    let both =
        AccountPlace { repository: Some(RepositoryId::generate()), project: Some(ProjectId::generate()) };
    let cases = [
        (agent(), "claude", place, work, "user_only"),
        (Caller::User, "claude", both, work, "one_place"),
        (Caller::User, "amp", place, work, "account_not_found"),
        (Caller::User, "claude", place, Account::Added(AccountId::generate()), "account_not_found"),
    ];
    for (caller, harness, place, account, code) in cases {
        let refused =
            hub.write(move |tx| set_default_account(tx, caller, (machine, harness), place, Some(account)));
        assert_eq!(refused.await.unwrap_err().code(), code);
    }
    assert_eq!(hub.default(machine, place).await, Account::First);
}
