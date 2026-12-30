//! Reads what an agent reports about tokens, cost and limits. What it leaves out stays unknown.

use huxflux_protocol::{Cost, LimitPool, Meter, TokenUse};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::harness_transcript::Output;

/// Not in ACP's stable part yet. Harnesses send it because we say that we read it.
pub(crate) const TOKEN_USAGE: &str = "token_usage";
/// Also not stable. Harnesses send it when something changes.
pub(crate) const QUOTA: &str = "quota/status_update";

/// No conversation comes near this. More would be a mistake, and could fill the counters.
const MOST_TOKENS: u64 = 1_000_000_000_000;
const MOST_COST: f64 = 1e9;
/// Of pools, and of meters in each.
const MOST_LIMITS: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub tokens: u64,
    pub size: Option<u64>,
    /// Of the whole conversation. With a subscription, it isn't what the user pays.
    pub cost: Option<Cost>,
}

/// For a harness that doesn't report each call to a model, but has numbers in its answer to the whole message.
///
/// ACP once left open whether those are for one message or the whole conversation, so each harness is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerTokens {
    /// For one message. Thoughts are in no other number, and nothing about the cache means that it wasn't used.
    ThoughtsApart,
}

fn count(of: &Value, field: &str) -> Option<u64> {
    of.get(field)?.as_u64().filter(|count| *count <= MOST_TOKENS)
}

/// In ACP, everything about the cache is a part of the input.
pub(crate) fn tokens(usage: &Value) -> Option<TokenUse> {
    let total = count(usage, "totalTokens")?;
    let (read, written) = (count(usage, "cachedReadTokens"), count(usage, "cachedWriteTokens"));
    let input = count(usage, "inputTokens")
        .and_then(|input| input.checked_sub(read?))
        .and_then(|input| input.checked_sub(written.unwrap_or(0)));
    Some(TokenUse {
        total,
        input,
        cache_read: read,
        cache_written: written,
        output: count(usage, "outputTokens"),
    })
}

/// Reads what an agent that this agent started itself used. The rest of what it does isn't shown.
pub(crate) fn tokens_of_another(update: &Value) -> Option<Output> {
    if update.get("sessionUpdate")? != TOKEN_USAGE {
        return None;
    }
    tokens(update.get("usage")?).map(Output::Tokens)
}

pub(crate) fn tokens_in_answer(answer: &Value, how: AnswerTokens) -> Option<TokenUse> {
    let AnswerTokens::ThoughtsApart = how;
    let usage = answer.get("usage")?;
    let (all_input, output) = (count(usage, "inputTokens")?, count(usage, "outputTokens")?);
    let thoughts = count(usage, "thoughtTokens").unwrap_or(0);
    let read = count(usage, "cachedReadTokens").unwrap_or(0);
    let output = output + thoughts;
    Some(TokenUse {
        total: all_input + output,
        input: all_input.checked_sub(read),
        cache_read: Some(read),
        cache_written: None,
        output: Some(output),
    })
    // A command that never reached a model says zero.
    .filter(|used| used.total > 0)
}

pub(crate) fn context(update: &Value) -> Option<Context> {
    let tokens = count(update, "used")?;
    let size = count(update, "size").filter(|size| *size > 0);
    Some(Context { tokens, size, cost: update.get("cost").and_then(cost) })
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked just before")]
fn cost(cost: &Value) -> Option<Cost> {
    let amount = cost.get("amount")?.as_f64().filter(|amount| (0.0..=MOST_COST).contains(amount))?;
    let currency = text(cost, "currency")?;
    Some(Cost { currency, micros: (amount * 1e6).round() as u64 })
}

fn text(of: &Value, field: &str) -> Option<String> {
    of.get(field)?.as_str().filter(|text| !text.is_empty()).map(ToOwned::to_owned)
}

fn number(of: &Value, field: &str) -> Option<f64> {
    of.get(field)?.as_f64().filter(|number| number.is_finite())
}

/// `None` if this isn't a list of limits. An empty list says that nothing is known about this account.
pub(crate) fn limits(quota: &Value) -> Option<Vec<LimitPool>> {
    let pools = quota.get("pools")?.as_array()?;
    Some(pools.iter().filter_map(pool).take(MOST_LIMITS).collect())
}

fn pool(pool: &Value) -> Option<LimitPool> {
    let meters = pool.get("meters").and_then(Value::as_array).into_iter().flatten();
    Some(LimitPool {
        id: text(pool, "poolId")?,
        label: text(pool, "label"),
        description: text(pool, "description"),
        // An app may open it.
        url: text(pool, "url").filter(|url| url.starts_with("https://")),
        state: text(pool, "state"),
        meters: meters.filter_map(meter).take(MOST_LIMITS).collect(),
    })
}

fn meter(meter: &Value) -> Option<Meter> {
    let resets_at = text(meter, "resetsAt").and_then(|at| at.parse::<Timestamp>().ok());
    Some(Meter {
        id: text(meter, "meterId")?,
        label: text(meter, "label"),
        used_percent: number(meter, "usedPercent"),
        used: number(meter, "used"),
        limit: number(meter, "limit"),
        remaining: number(meter, "remaining"),
        unit: text(meter, "unit"),
        window: text(meter, "window"),
        resets_at_ms: resets_at.map(Timestamp::as_millisecond),
        status: text(meter, "status"),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_parts_never_overlap_and_what_is_missing_stays_unknown() {
        let part = |input, cache_read, cache_written, output| TokenUse {
            total: 1000,
            input,
            cache_read,
            cache_written,
            output,
        };
        for (usage, expected) in [
            (
                json!({ "inputTokens": 900, "outputTokens": 100, "cachedReadTokens": 700, "cachedWriteTokens": 150 }),
                part(Some(50), Some(700), Some(150), Some(100)),
            ),
            (
                json!({ "inputTokens": 900, "outputTokens": 100, "cachedReadTokens": 0 }),
                part(Some(900), Some(0), None, Some(100)),
            ),
            // Some of the input may be from the cache.
            (json!({ "inputTokens": 900, "outputTokens": 100 }), part(None, None, None, Some(100))),
            (json!({ "cachedReadTokens": null }), part(None, None, None, None)),
            // It counts in another way than ACP says.
            (json!({ "inputTokens": 5, "cachedReadTokens": 700 }), part(None, Some(700), None, None)),
        ] {
            let mut usage = usage;
            usage["totalTokens"] = 1000.into();
            assert_eq!(tokens(&usage), Some(expected), "{usage}");
        }
        assert_eq!(tokens(&json!({ "inputTokens": 5 })), None);
        assert_eq!(tokens(&json!({ "totalTokens": u64::MAX })), None, "a mistake can't fill the counters");
    }

    #[test]
    fn only_tokens_are_read_from_other_agents() {
        let update = json!({ "sessionUpdate": "token_usage", "usage": { "totalTokens": 9 } });
        assert!(matches!(tokens_of_another(&update), Some(Output::Tokens(used)) if used.total == 9));
        assert!(tokens_of_another(&json!({ "sessionUpdate": "plan", "entries": [] })).is_none());
    }

    #[test]
    fn numbers_in_the_answer_have_the_thoughts_added() {
        let read = |usage: Value| tokens_in_answer(&json!({ "usage": usage }), AnswerTokens::ThoughtsApart);
        let usage = json!({ "inputTokens": 900, "outputTokens": 60, "thoughtTokens": 40,
            "cachedReadTokens": 700, "totalTokens": 960 });
        let expected = TokenUse {
            total: 1000,
            input: Some(200),
            cache_read: Some(700),
            cache_written: None,
            output: Some(100),
        };
        assert_eq!(read(usage), Some(expected));
        assert_eq!(read(json!({ "inputTokens": 0, "outputTokens": 0, "totalTokens": 0 })), None);
        assert_eq!(read(Value::Null), None);
    }

    #[test]
    fn context_and_cost_are_read_only_if_they_make_sense() {
        let read = |update: Value| context(&update).map(|now| (now.tokens, now.size, now.cost));
        let cost = |micros| Some(Cost { currency: "USD".into(), micros });
        let usd = |amount: Value| json!({ "used": 5, "size": 200, "cost": { "amount": amount, "currency": "USD" } });
        assert_eq!(read(usd(json!(0.012_345_6))), Some((5, Some(200), cost(12346))));
        assert_eq!(read(usd(json!(0))), Some((5, Some(200), cost(0))));
        for unknown in [json!(-1), json!(1e300), json!("1"), json!(null)] {
            assert_eq!(read(usd(unknown)), Some((5, Some(200), None)));
        }
        assert_eq!(read(json!({ "used": 5, "size": 0 })), Some((5, None, None)));
        assert_eq!(read(json!({ "size": 200 })), None);
    }

    #[test]
    fn limits_keep_what_the_harness_says_and_nothing_else() {
        let quota = json!({ "pools": [
            { "poolId": "plan", "label": "Plan usage", "url": "javascript:alert(1)", "state": "available", "meters": [
                { "meterId": "five_hour", "usedPercent": 12.5, "window": "PT5H",
                  "resetsAt": "1970-01-01T00:00:02Z", "status": "ok" },
                { "meterId": "seven_day", "resetsAt": "soon" },
                { "label": "without a name" },
            ] },
            { "poolId": "credits" },
            "nonsense",
        ] });
        let pools = limits(&quota).unwrap();
        assert_eq!(pools.iter().map(|pool| pool.id.as_str()).collect::<Vec<_>>(), ["plan", "credits"]);
        assert_eq!(
            (pools[0].url.as_deref(), pools[0].meters.len()),
            (None, 2),
            "an app may open the address"
        );
        let [first, second] = &pools[0].meters[..] else { panic!("{pools:?}") };
        assert_eq!((first.used_percent, first.resets_at_ms), (Some(12.5), Some(2000)));
        assert_eq!((second.used_percent, second.resets_at_ms, &second.status), (None, None, &None));
        assert_eq!(limits(&json!({ "pools": [] })), Some(vec![]));
        assert_eq!(limits(&json!({})), None);
    }
}
