use huxflux_kernel::MachineId;
use huxflux_machines::{machine_name, rename_machine};
use huxflux_policy::Caller;

use crate::{accounts::agent, support::hub};

#[tokio::test]
async fn only_the_user_gives_it_another_name() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    for (caller, id, name, expected) in [
        (Caller::User, machine, " Studio ", Ok(())),
        (Caller::User, machine, "Studio", Ok(())),
        (Caller::User, machine, " ", Err("invalid_name")),
        (Caller::User, MachineId::generate(), "Other", Err("machine_not_found")),
        (agent(), machine, "Mine", Err("user_only")),
    ] {
        let done = hub.write(move |tx| rename_machine(tx, caller, id, name)).await;
        assert_eq!(done.map_err(|error| error.code()), expected, "{name}");
    }
    let name = hub.store.read(move |connection| machine_name(connection, machine)).await.unwrap();
    assert_eq!(name.as_deref(), Some("Studio"));
    let renamed = hub.event_kinds().await.into_iter().filter(|kind| kind == "machine.renamed");
    assert_eq!(renamed.count(), 1, "the same name again is no change");
}
