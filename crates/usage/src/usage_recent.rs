//! What was used in the last 24 hours, 7 days and 30 days, whatever the user's time zone is.

use std::collections::{BTreeMap, BTreeSet};

use huxflux_kernel::{Account, AgentId, MachineId};
use serde::Serialize;
use utoipa::ToSchema;

use crate::usage_model::Sum;

/// Only work that went through this hub. What the user did with the same account elsewhere isn't in here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct RecentUsage {
    pub all: Recent,
    /// Every harness that was used in the last 30 days, with all its accounts on all machines.
    pub harnesses: Vec<HarnessRecent>,
    /// Every account that was used in the last 30 days.
    pub accounts: Vec<AccountRecent>,
}

/// In whole hours: the one that is going on, and those before it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Recent {
    pub last_24_hours: RecentSum,
    pub last_7_days: RecentSum,
    pub last_30_days: RecentSum,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct RecentSum {
    #[serde(flatten)]
    pub sum: Sum,
    /// How many agents used something. One that changed its harness or account counts for each of them, and once in
    /// the sum of both.
    pub agents: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct HarnessRecent {
    pub harness: String,
    #[serde(flatten)]
    pub recent: Recent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountRecent {
    pub machine: MachineId,
    pub harness: String,
    pub account: Account,
    #[serde(flatten)]
    pub recent: Recent,
}

/// What one agent used with one account.
#[derive(Clone, Debug)]
pub(crate) struct AgentPart {
    pub(crate) agent: AgentId,
    pub(crate) machine: MachineId,
    pub(crate) harness: String,
    pub(crate) account: Account,
    pub(crate) sum: Sum,
}

/// How far back each sum goes, in hours.
pub(crate) const SPANS: [i64; 3] = [24, 7 * 24, 30 * 24];

#[derive(Default)]
struct Counted {
    sums: [Sum; 3],
    agents: [BTreeSet<AgentId>; 3],
}

impl Counted {
    fn add(&mut self, span: usize, part: &AgentPart) {
        if let (Some(sum), Some(agents)) = (self.sums.get_mut(span), self.agents.get_mut(span)) {
            sum.add(&part.sum);
            agents.insert(part.agent);
        }
    }

    fn done(self) -> Recent {
        let [day, week, month] = self.sums;
        let [in_day, in_week, in_month] = self.agents;
        let one = |sum, agents: BTreeSet<AgentId>| RecentSum { sum, agents: agents.len() as u64 };
        Recent {
            last_24_hours: one(day, in_day),
            last_7_days: one(week, in_week),
            last_30_days: one(month, in_month),
        }
    }
}

/// `parts` has those of each of `SPANS`.
pub(crate) fn recent(parts: [Vec<AgentPart>; 3]) -> RecentUsage {
    let mut all = Counted::default();
    let mut harnesses: BTreeMap<String, Counted> = BTreeMap::new();
    let mut accounts: BTreeMap<(MachineId, String, Account), Counted> = BTreeMap::new();
    for (span, parts) in parts.into_iter().enumerate() {
        for part in parts {
            all.add(span, &part);
            harnesses.entry(part.harness.clone()).or_default().add(span, &part);
            let account = (part.machine, part.harness.clone(), part.account);
            accounts.entry(account).or_default().add(span, &part);
        }
    }
    let harness = |(harness, counted): (_, Counted)| HarnessRecent { harness, recent: counted.done() };
    let account = |((machine, harness, account), counted): (_, Counted)| AccountRecent {
        machine,
        harness,
        account,
        recent: counted.done(),
    };
    RecentUsage {
        all: all.done(),
        harnesses: harnesses.into_iter().map(harness).collect(),
        accounts: accounts.into_iter().map(account).collect(),
    }
}
