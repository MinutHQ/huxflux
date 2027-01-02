//! What the commands about accounts share.

use huxflux_kernel::{Account, AccountId, AgentId, MachineId, Result, SpoolId};
use huxflux_machines::{AccountPlace, NamedAccount, accounts, add_account, default_account};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{HARNESSES, KnownHarness, KnownHarnesses, RunnerEvent, RunnerMessage};

use crate::support::{Hub, hub};

/// A machine with `claude`, which can have several accounts, `amp`, which can't, and `codex`, which is missing.
pub(crate) async fn with_harnesses() -> (Hub, MachineId) {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let harness = |name: &str, accounts, installed| KnownHarness {
        name: name.into(),
        title: name.into(),
        installed,
        install: None,
        sign_in: None,
        accounts,
    };
    let harnesses =
        vec![harness("claude", true, true), harness("amp", false, true), harness("codex", true, false)];
    let data = serde_json::to_value(KnownHarnesses { harnesses }).unwrap();
    link.say(RunnerMessage::Event(RunnerEvent { seq: 1, kind: HARNESSES.into(), command: None, data })).await;
    link.hear().await;
    (hub, machine)
}

pub(crate) fn agent() -> Caller {
    Caller::Agent(Subject { agent: AgentId::generate(), project: None })
}

impl Hub {
    pub(crate) async fn add(&self, machine: MachineId, name: &'static str) -> Result<AccountId> {
        self.write(move |tx| add_account(tx, Caller::User, machine, "claude", name)).await
    }

    pub(crate) async fn named(&self, machine: MachineId) -> Vec<(Account, String)> {
        let all = self.store.read(move |connection| accounts(connection, machine)).await.unwrap();
        let claude = all.into_iter().filter(|one| one.harness == "claude");
        claude.map(|NamedAccount { account, name, .. }| (account, name)).collect()
    }

    pub(crate) async fn default(&self, machine: MachineId, place: AccountPlace) -> Account {
        let read = self.store.read(move |connection| default_account(connection, machine, "claude", place));
        read.await.unwrap()
    }
}
