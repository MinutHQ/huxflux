use std::collections::BTreeMap;

use huxflux_access::rights;
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_tools::role;
use serde_json::Value;

use crate::{
    agents_accounts::seat_on,
    agents_choices::{Choice, EFFORT, MODEL, Wanted, category_of, check_reason},
    agents_choices_store::save_reason,
    agents_harness_store::offered,
    agents_model::agent_not_found,
    agents_offers::{Place, choices_in, usual_account, with_account},
    agents_queries::leads,
    agents_seat::Seat,
    agents_store, agents_usage_store,
    commands::{change_harness::switch_harness, set_settings::apply_settings},
};

/// A leader's choice for a worker of its project, from the worker's next turn on. The user can change it at any
/// time, with `change_harness` and `set_settings`.
pub fn choose_for_worker(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: AgentId,
    wanted: Wanted,
    reason: &str,
) -> Result<()> {
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let is_leader = match caller {
        Caller::User | Caller::Outside(_) => false,
        Caller::Agent(own) => own.agent != id && leads(tx.connection(), own.agent, id)?,
    };
    if !is_leader {
        return Err(Error::denied("leaders_only", "Only its leader can choose for a worker."));
    }
    let reason = check_reason(reason)?;
    if agents_usage_store::limit(tx.connection(), id)?.is_some() {
        let text = "The worker has reached a usage limit, and the user is asked what to do.";
        return Err(Error::conflict("usage_limit", text));
    }
    let project = role(tx.connection(), id)?.1;
    let offered = offered(tx.connection(), id, &agent.harness)?;
    let before = Choice::of(&agent.harness, &agent.settings, offered.as_ref());
    let before = Choice { account: Some(agent.account), ..before };
    let default = choices_in(tx.connection(), project)?.default;
    let mut like = vec![agent.seat()];
    if let Caller::Agent(leader) = caller {
        like.extend(seat_on(tx.connection(), leader.agent, agent.machine)?);
    }
    let name = wanted.account.clone();
    let choice = wanted.complete(&before, default.as_ref());
    let place = (agent.machine, project);
    let choice = with_account(tx.connection(), place, &like, choice, name.as_deref())?;
    Place::new(tx, place, &like, Some(agent.seat()))?.check(&choice, true)?;
    if let Some(id) = agent.connection {
        rights(tx.connection(), id)?.check_place(agent.machine, &choice.harness)?;
    }
    if choice.harness != agent.harness {
        // Another harness would start without the permission mode that the user chose.
        if agent.settings.keys().any(|name| category_of(offered.as_ref(), name).is_none()) {
            let text = "The user has chosen how this worker is set, so only they can change its harness.";
            return Err(Error::denied("user_only", text));
        }
    }
    let usual = || usual_account(tx.connection(), place, &like, &choice.harness);
    let account = choice.account.map_or_else(usual, Ok)?;
    let seat = Seat { harness: choice.harness, account };
    if seat != agent.seat() {
        switch_harness(tx, caller, &agent, &seat)?;
    }
    let settings = [(MODEL, choice.model), (EFFORT, choice.effort)];
    let settings: BTreeMap<_, _> =
        settings.into_iter().map(|(name, value)| (name.to_owned(), value.map(Value::from))).collect();
    apply_settings(tx, caller, id, settings)?;
    save_reason(tx.connection(), id, Some(&reason))
}
