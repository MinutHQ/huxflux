//! Sums, and the rules for what a harness doesn't say.

use std::collections::BTreeMap;

use huxflux_agents::Context;
use huxflux_kernel::{Account, AgentId, Error, MachineId, Result, TurnId};
use huxflux_protocol::{Cost, TokenUse};
use jiff::{SignedDuration, Timestamp, ToSpan, civil::Date, tz::TimeZone};
use serde::Serialize;
use utoipa::ToSchema;

pub(crate) const HOUR_MS: i64 = 60 * 60 * 1000;
const MOST_DAYS: u16 = 366;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Sum {
    /// Missing if no turn has a number. A part is missing if nothing at all is known about it.
    pub tokens: Option<TokenUse>,
    /// As harnesses worked it out, one for each currency. With a subscription, it isn't what the user pays.
    pub costs: Vec<Cost>,
    pub turns: u64,
    /// Turns whose harness hasn't said what they used. With any of these, the real sum is higher.
    pub turns_unknown: u64,
}

fn add_part(sum: &mut Option<u64>, more: Option<u64>) {
    if let Some(more) = more {
        *sum = Some(sum.unwrap_or(0).saturating_add(more));
    }
}

impl Sum {
    pub(crate) fn add(&mut self, more: &Self) {
        if let Some(more) = &more.tokens {
            let sum = self.tokens.get_or_insert_default();
            sum.total = sum.total.saturating_add(more.total);
            add_part(&mut sum.input, more.input);
            add_part(&mut sum.cache_read, more.cache_read);
            add_part(&mut sum.cache_written, more.cache_written);
            add_part(&mut sum.output, more.output);
        }
        more.costs.iter().for_each(|cost| self.add_cost(cost));
        self.turns += more.turns;
        self.turns_unknown += more.turns_unknown;
    }

    /// Different currencies are never added up.
    pub(crate) fn add_cost(&mut self, more: &Cost) {
        match self.costs.iter_mut().find(|known| known.currency == more.currency) {
            Some(known) => known.micros = known.micros.saturating_add(more.micros),
            None => self.costs.push(more.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentUsage {
    #[serde(flatten)]
    pub sum: Sum,
    /// How full its memory was after the last turn. Missing if the harness it uses now didn't say.
    pub context: Option<Context>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct TurnUsage {
    pub turn: TurnId,
    pub harness: String,
    pub account: Account,
    pub tokens: Option<TokenUse>,
    pub cost: Option<Cost>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProjectUsage {
    pub all: Sum,
    /// Everyone who worked in it, the leader too, with what they used while they were in it.
    pub agents: Vec<AgentSum>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentSum {
    pub agent: AgentId,
    #[serde(flatten)]
    pub sum: Sum,
}

/// For one account of a harness on a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct HarnessSum {
    pub machine: MachineId,
    pub harness: String,
    pub account: Account,
    #[serde(flatten)]
    pub sum: Sum,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Day {
    /// Such as `2026-12-30`.
    pub date: String,
    pub harnesses: Vec<HarnessSum>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Period {
    pub all: Sum,
    pub harnesses: Vec<HarnessSum>,
    /// Only days on which something was used, the oldest first.
    pub days: Vec<Day>,
}

/// One account in one hour, from every agent.
#[derive(Clone, Debug)]
pub(crate) struct AccountHour {
    pub(crate) hour: i64,
    pub(crate) machine: MachineId,
    pub(crate) harness: String,
    pub(crate) account: Account,
    pub(crate) sum: Sum,
}

/// The last days up to now, as the user's calendar has them.
pub(crate) struct Days {
    zone: TimeZone,
    pub(crate) first_hour: i64,
}

impl Days {
    pub(crate) fn last(count: u16, zone: Option<&str>, now: Timestamp) -> Result<Self> {
        if !(1..=MOST_DAYS).contains(&count) {
            let text = format!("Choose between 1 and {MOST_DAYS} days.");
            return Err(Error::invalid("invalid_days", text));
        }
        let zone = TimeZone::get(zone.unwrap_or("UTC")).map_err(|_| {
            Error::invalid("invalid_time_zone", "Give the name of a time zone, such as Europe/Stockholm.")
        })?;
        let today = now.to_zoned(zone.clone()).date();
        let first = today.saturating_sub((i32::from(count) - 1).days());
        let start = zone.to_timestamp(first.at(0, 0, 0, 0)).unwrap_or(Timestamp::MIN);
        // An hour that is only partly in the first day counts for the day in which it began.
        let first_hour = start.saturating_add(SignedDuration::from_millis(HOUR_MS - 1));
        let first_hour = first_hour.unwrap_or(start).as_millisecond().div_euclid(HOUR_MS);
        Ok(Self { zone, first_hour })
    }

    fn date(&self, hour: i64) -> Date {
        let start = Timestamp::from_millisecond(hour.saturating_mul(HOUR_MS)).unwrap_or(Timestamp::MAX);
        start.to_zoned(self.zone.clone()).date()
    }

    pub(crate) fn sum(&self, hours: Vec<AccountHour>) -> Period {
        type Accounts = BTreeMap<(MachineId, String, Account), Sum>;
        let (mut all, mut accounts, mut days) = (Sum::default(), Accounts::new(), BTreeMap::new());
        for AccountHour { hour, machine, harness, account, sum } in hours {
            all.add(&sum);
            let day: &mut Accounts = days.entry(self.date(hour)).or_default();
            day.entry((machine, harness.clone(), account)).or_default().add(&sum);
            accounts.entry((machine, harness, account)).or_default().add(&sum);
        }
        let listed = |accounts: Accounts| {
            let one = |((machine, harness, account), sum)| HarnessSum { machine, harness, account, sum };
            accounts.into_iter().map(one).collect()
        };
        let day = |(date, accounts): (Date, _)| Day { date: date.to_string(), harnesses: listed(accounts) };
        Period { all, days: days.into_iter().map(day).collect(), harnesses: listed(accounts) }
    }
}

/// What is new since the last sum of the same conversation. `None` if that can't be known.
pub(crate) fn spent(before: Option<&Cost>, now: &Cost, from_start: bool) -> Option<Cost> {
    let micros = match before {
        Some(before) if before.currency != now.currency => return None,
        // A lower sum means that the harness has begun to count again.
        Some(before) => now.micros.checked_sub(before.micros).unwrap_or(now.micros),
        None if from_start => now.micros,
        None => return None,
    };
    Some(Cost { micros, ..now.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(micros: u64) -> Cost {
        Cost { currency: "USD".into(), micros }
    }

    fn used(total: u64, output: Option<u64>) -> Sum {
        let tokens = Some(TokenUse { total, output, ..TokenUse::default() });
        Sum { tokens, costs: vec![usd(1)], turns: 1, turns_unknown: 0 }
    }

    #[test]
    fn only_what_is_new_in_a_conversation_costs_something() {
        for (before, now, from_start, expected) in [
            (None, 5, true, Some(5)),
            // It may have costs from long ago.
            (None, 5, false, None),
            (Some(5), 8, true, Some(3)),
            (Some(5), 8, false, Some(3)),
            (Some(5), 5, false, Some(0)),
            (Some(5), 2, false, Some(2)),
        ] {
            let new = spent(before.map(usd).as_ref(), &usd(now), from_start);
            assert_eq!(new, expected.map(usd), "{before:?} {now} {from_start}");
        }
        let credits = Cost { currency: "credits".into(), micros: 9 };
        assert_eq!(spent(Some(&usd(5)), &credits, false), None);
    }

    #[test]
    fn unknown_is_never_added_as_zero_and_currencies_stay_apart() {
        let mut sum = Sum::default();
        sum.add(&Sum { turns: 1, turns_unknown: 1, ..Sum::default() });
        assert_eq!(sum.tokens, None);
        sum.add(&used(10, None));
        assert_eq!(sum.tokens, Some(TokenUse { total: 10, ..TokenUse::default() }));
        sum.add(&used(10, Some(4)));
        assert_eq!(sum.tokens, Some(TokenUse { total: 20, output: Some(4), ..TokenUse::default() }));
        let credits = Cost { currency: "credits".into(), micros: 9 };
        sum.add_cost(&credits);
        assert_eq!((sum.costs, sum.turns, sum.turns_unknown), (vec![usd(2), credits], 3, 1));
    }

    #[test]
    fn days_are_those_of_the_users_calendar() {
        // 23:30 in Stockholm on the 29th.
        let now: Timestamp = "2026-12-29T22:30:00Z".parse().unwrap();
        let hour = |at: &str| at.parse::<Timestamp>().unwrap().as_millisecond() / HOUR_MS;
        let machine = MachineId::generate();
        let at = |at| AccountHour {
            hour: hour(at),
            machine,
            harness: "a".into(),
            account: Account::First,
            sum: used(1, None),
        };
        let dates = |zone, count: u16| {
            let days = Days::last(count, Some(zone), now).unwrap();
            let hours = ["2026-12-28T22:00:00Z", "2026-12-28T23:00:00Z", "2026-12-29T22:00:00Z"];
            let hours = hours.into_iter().map(at).filter(|one| one.hour >= days.first_hour).collect();
            let period = days.sum(hours);
            let sums = period.days.iter().map(|day| (day.date.clone(), day.harnesses[0].sum.turns));
            (sums.collect::<Vec<_>>(), period.all.turns, period.harnesses[0].sum.turns)
        };
        let day = |date: &str, turns| (date.to_owned(), turns);
        assert_eq!(dates("Europe/Stockholm", 1), (vec![day("2026-12-29", 2)], 2, 2));
        assert_eq!(dates("Europe/Stockholm", 2), (vec![day("2026-12-28", 1), day("2026-12-29", 2)], 3, 3));
        assert_eq!(dates("UTC", 1), (vec![day("2026-12-29", 1)], 1, 1));
        assert_eq!(dates("UTC", 2), (vec![day("2026-12-28", 2), day("2026-12-29", 1)], 3, 3));
        // Half an hour apart: the hour that begins on the day before counts there, and is left out.
        assert_eq!(dates("Asia/Kolkata", 1), (vec![day("2026-12-30", 1)], 1, 1));
    }

    #[test]
    fn wrong_days_and_zones_are_refused() {
        let code = |days, zone| Days::last(days, zone, Timestamp::UNIX_EPOCH).err().map(|error| error.code());
        assert_eq!(code(366, None), None);
        assert_eq!(code(0, None), Some("invalid_days"));
        assert_eq!(code(367, None), Some("invalid_days"));
        assert_eq!(code(1, Some("Mars")), Some("invalid_time_zone"));
    }
}
