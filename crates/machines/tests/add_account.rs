use huxflux_kernel::{Account, MachineId};
use huxflux_machines::{accounts, add_account};
use huxflux_policy::Caller;

use crate::accounts::{agent, with_harnesses};

#[tokio::test]
async fn the_login_that_was_there_is_the_first_account() {
    let (hub, machine) = with_harnesses().await;
    assert_eq!(hub.named(machine).await, [(Account::First, "Main".into())]);
    let work = hub.add(machine, " Work ").await.unwrap();
    let all = hub.named(machine).await;
    assert_eq!(all, [(Account::First, "Main".into()), (Account::Added(work), "Work".into())]);
    let listed = hub.store.read(move |connection| accounts(connection, machine)).await.unwrap();
    let amp = listed.iter().filter(|one| one.harness == "amp").count();
    assert_eq!((amp, listed.len()), (1, 3), "what isn't installed has none");
    let kinds = hub.event_kinds().await;
    assert_eq!(kinds.iter().filter(|kind| *kind == "machine.accounts_changed").count(), 1);
}

#[tokio::test]
async fn what_can_not_be_added_is_refused() {
    let (hub, machine) = with_harnesses().await;
    hub.add(machine, "Work").await.unwrap();
    for (name, code) in [("work", "name_taken"), ("main", "name_taken"), (" ", "invalid_name")] {
        assert_eq!(hub.add(machine, name).await.unwrap_err().code(), code, "{name}");
    }
    let cases = [
        (Caller::User, machine, "amp", "accounts_unsupported"),
        (Caller::User, machine, "codex", "harness_missing"),
        (Caller::User, machine, "unknown", "harness_missing"),
        (Caller::User, MachineId::generate(), "claude", "machine_not_found"),
        (agent(), machine, "claude", "user_only"),
    ];
    for (caller, machine, harness, code) in cases {
        let refused = hub.write(move |tx| add_account(tx, caller, machine, harness, "Other")).await;
        assert_eq!(refused.unwrap_err().code(), code);
    }
    assert_eq!(hub.named(machine).await.len(), 2);
}
