use huxflux_agents::Seat;
use huxflux_kernel::{Account, MachineId};
use huxflux_protocol::{LimitPool, Meter};
use serde::Serialize;
use utoipa::ToSchema;

/// The usage limits of one account of a harness on a machine.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct AccountLimits {
    pub machine: MachineId,
    pub harness: String,
    pub account: Account,
    /// Empty if the harness hasn't said anything.
    pub pools: Vec<LimitPool>,
    /// They can be older than now, because a harness only says something while it works.
    pub reported_at_ms: Option<i64>,
    /// An agent is held up by a limit now.
    pub reached: bool,
    /// When that limit resets, if the harness said so.
    pub reached_until_ms: Option<i64>,
}

impl AccountLimits {
    pub(crate) fn new(machine: MachineId, Seat { harness, account }: Seat) -> Self {
        let (pools, reported_at_ms) = (Vec::new(), None);
        Self { machine, harness, account, pools, reported_at_ms, reached: false, reached_until_ms: None }
    }

    pub(crate) fn seat(&self) -> Seat {
        Seat { harness: self.harness.clone(), account: self.account }
    }

    pub(crate) fn hold(&mut self, until_ms: Option<i64>) {
        (self.reached, self.reached_until_ms) = (true, until_ms);
    }
}

/// Once a limit has reset, nothing is known about how much of it is used.
pub(crate) fn forget_past(pools: &mut [LimitPool], now_ms: i64) {
    for pool in pools {
        let mut has_reset = false;
        for meter in &mut pool.meters {
            if meter.resets_at_ms.is_some_and(|at| at <= now_ms) {
                *meter = Meter {
                    used_percent: None,
                    used: None,
                    remaining: None,
                    resets_at_ms: None,
                    status: None,
                    ..meter.clone()
                };
                has_reset = true;
            }
        }
        if has_reset && pool.state.as_deref() == Some("exhausted") {
            pool.state = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(resets_at_ms: Option<i64>) -> Meter {
        Meter {
            id: "week".into(),
            label: Some("Weekly limit".into()),
            used_percent: Some(100.0),
            used: Some(5.0),
            limit: Some(5.0),
            remaining: Some(0.0),
            unit: Some("USD".into()),
            window: Some("P7D".into()),
            resets_at_ms,
            status: Some("exceeded".into()),
        }
    }

    fn pool(resets_at_ms: Option<i64>, state: &str) -> LimitPool {
        LimitPool {
            id: "plan".into(),
            label: None,
            description: None,
            url: None,
            state: Some(state.into()),
            meters: vec![meter(resets_at_ms)],
        }
    }

    #[test]
    fn a_limit_that_has_reset_says_nothing_about_now() {
        let after = |mut pools: Vec<LimitPool>| {
            forget_past(&mut pools, 100);
            pools.remove(0)
        };
        for still in [Some(101), None] {
            assert_eq!(after(vec![pool(still, "exhausted")]), pool(still, "exhausted"));
        }
        let past = after(vec![pool(Some(100), "exhausted")]);
        assert_eq!(past.state, None);
        let left = &past.meters[0];
        assert_eq!(
            (left.used_percent, left.used, left.remaining, left.resets_at_ms),
            (None, None, None, None)
        );
        assert_eq!(
            (left.status.as_deref(), left.limit, left.window.as_deref()),
            (None, Some(5.0), Some("P7D"))
        );
        assert_eq!(after(vec![pool(Some(1), "unavailable")]).state.as_deref(), Some("unavailable"));
    }
}
