use huxflux_kernel::{Error, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    pulls_events::PullEvent,
    pulls_host::HostErrorKind,
    pulls_store::{Account, Place, account, is_checking, places, save_account, save_place},
};

/// Asks a code host again now, such as after the user signed in there. Also about repositories that it refused.
/// It doesn't wait for the background's share of the limit.
/// One that asked to wait isn't asked.
pub fn check_code_host(tx: &mut Tx<'_>, caller: Caller, host: &str) -> Result<()> {
    caller.require_user()?;
    let now_ms = tx.now().as_millisecond();
    let before = account(tx.connection(), host)?;
    let limited = HostErrorKind::RateLimited { until_ms: None }.code();
    let asked_to_wait = before.problem.as_ref().is_some_and(|problem| problem.code == limited);
    if asked_to_wait && before.wait_until_ms > now_ms {
        let text = "The code host asked to wait. Huxflux goes on by itself when it may.";
        return Err(Error::conflict("host_asked_to_wait", text));
    }
    let all = places(tx.connection(), host)?;
    let has_trouble = |place: &Place| place.failures > 0 || place.problem.is_some();
    let mut is_first = before.problem.is_some() || !all.iter().any(has_trouble);
    for place in all {
        let has_trouble = has_trouble(&place);
        if !has_trouble && !is_first {
            continue;
        }
        // One is enough to know whether the account works. The others then go on as planned.
        let next_at_ms = if is_first { Some(now_ms) } else { place.next_at_ms.map(|next| next.min(now_ms)) };
        is_first = false;
        let is_asked = next_at_ms.is_some();
        save_place(tx.connection(), host, &Place { wait_until_ms: 0, next_at_ms, is_asked, ..place })?;
    }
    // Without any repository there is nothing to ask, so nobody knows whether the problem is still there.
    let problem = before.problem.filter(|_| !is_first);
    let after = Account { wait_until_ms: 0, problem, ..before };
    save_account(tx.connection(), host, &after)?;
    let is_checking = is_checking(tx.connection(), host)?;
    let event = PullEvent::HostChanged { problem: after.problem, waits_until_ms: None, is_checking };
    tx.publish(NewEvent::new(format!("code-host:{host}"), Some(caller.name()), &event)?)
}
