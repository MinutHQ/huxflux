use huxflux_kernel::{Error, Result};
use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Nothing is shown between these times. What still waits at the end is then sent as one notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct QuietHours {
    /// Such as `22:00`.
    #[schema(value_type = String)]
    pub from: Time,
    #[schema(value_type = String)]
    pub to: Time,
    /// Such as `Europe/Stockholm`.
    pub zone: String,
}

impl QuietHours {
    pub(crate) fn check(&self) -> Result<()> {
        if self.from == self.to {
            return Err(Error::invalid("invalid_hours", "Quiet hours need two different times."));
        }
        TimeZone::get(&self.zone).map(drop).map_err(|_| {
            Error::invalid("unknown_zone", "Use the name of a time zone, such as \"Europe/Stockholm\".")
        })
    }

    /// When they end, if they are now.
    pub(crate) fn end(&self, now: Timestamp) -> Result<Option<Timestamp>> {
        let zone = TimeZone::get(&self.zone)?;
        let here = now.to_zoned(zone.clone());
        let time = here.time();
        let over_midnight = self.from > self.to;
        let is_quiet = if over_midnight {
            time >= self.from || time < self.to
        } else {
            (self.from..self.to).contains(&time)
        };
        if !is_quiet {
            return Ok(None);
        }
        let day = if over_midnight && time >= self.from { here.date().tomorrow()? } else { here.date() };
        let end = zone.to_zoned(day.to_datetime(self.to))?.timestamp();
        // On the day when clocks go back, the end can come twice.
        Ok(Some(end).filter(|end| *end > now))
    }

    /// All that are between these times or go on then.
    pub(crate) fn between(&self, from: Timestamp, until: Timestamp) -> Result<Vec<(Timestamp, Timestamp)>> {
        let zone = TimeZone::get(&self.zone)?;
        let at = |day: Date, time| zone.to_zoned(day.to_datetime(time)).map(|zoned| zoned.timestamp());
        let mut day = from.to_zoned(zone.clone()).date().yesterday()?;
        let mut all = Vec::new();
        loop {
            let start = at(day, self.from)?;
            if start >= until {
                return Ok(all);
            }
            let end = at(if self.from > self.to { day.tomorrow()? } else { day }, self.to)?;
            if end > from {
                all.push((start, end));
            }
            day = day.tomorrow()?;
        }
    }
}

/// Such as `1 Jan, 14:05`, on the clock of the user if that is known, and otherwise of this computer.
pub(crate) fn shown_time(at_ms: i64, zone: Option<&str>) -> String {
    let zone = zone.and_then(|zone| TimeZone::get(zone).ok()).unwrap_or_else(TimeZone::system);
    let at = Timestamp::from_millisecond(at_ms).unwrap_or_default();
    at.to_zoned(zone).strftime("%-d %b, %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(from: &str, to: &str, now: &str) -> Option<String> {
        let hours = QuietHours {
            from: from.parse().unwrap(),
            to: to.parse().unwrap(),
            zone: "Europe/Stockholm".into(),
        };
        hours.check().unwrap();
        hours.end(now.parse().unwrap()).unwrap().map(|end| end.to_string())
    }

    #[test]
    fn quiet_hours_follow_the_clock_on_the_wall() {
        for (from, to, now, expected) in [
            ("22:00", "07:00", "2026-01-01T20:59:59Z", None),
            ("22:00", "07:00", "2026-01-01T21:00:00Z", Some("2026-01-02T06:00:00Z")),
            ("22:00", "07:00", "2026-01-02T05:59:59Z", Some("2026-01-02T06:00:00Z")),
            ("22:00", "07:00", "2026-01-02T06:00:00Z", None),
            ("12:00", "13:00", "2026-01-01T11:30:00Z", Some("2026-01-01T12:00:00Z")),
            ("12:00", "13:00", "2026-01-01T12:00:00Z", None),
            // Clocks go forward in this night, so it is an hour shorter.
            ("22:00", "07:00", "2026-03-28T21:00:00Z", Some("2026-03-29T05:00:00Z")),
        ] {
            assert_eq!(end(from, to, now).as_deref(), expected, "{from} to {to} at {now}");
        }
    }

    #[test]
    fn they_can_be_known_ahead() {
        let between = |from: &str, to: &str, now: &str, until: &str| {
            let (from, to) = (from.parse().unwrap(), to.parse().unwrap());
            let all = QuietHours { from, to, zone: "Europe/Stockholm".into() }
                .between(now.parse().unwrap(), until.parse().unwrap());
            let text = |(from, to): (Timestamp, Timestamp)| format!("{from} {to}");
            all.unwrap().into_iter().map(text).collect::<Vec<_>>()
        };
        let night = "2026-01-01T21:00:00Z 2026-01-02T06:00:00Z";
        for now in ["2026-01-01T20:00:00Z", "2026-01-02T05:00:00Z"] {
            assert_eq!(between("22:00", "07:00", now, "2026-01-02T08:00:00Z"), [night], "{now}");
        }
        assert_eq!(between("22:00", "07:00", "2026-01-01T06:00:00Z", "2026-01-01T18:00:00Z"), [""; 0]);
        let noon = "2026-01-01T11:00:00Z 2026-01-01T12:00:00Z";
        assert_eq!(between("12:00", "13:00", "2026-01-01T06:00:00Z", "2026-01-01T18:00:00Z"), [noon]);
    }

    #[test]
    fn quiet_hours_have_two_times_and_a_known_zone() {
        let hours = |to: &str, zone: &str| QuietHours {
            from: "22:00".parse().unwrap(),
            to: to.parse().unwrap(),
            zone: zone.into(),
        };
        assert_eq!(hours("22:00", "UTC").check().unwrap_err().code(), "invalid_hours");
        assert_eq!(hours("07:00", "Moon/Base").check().unwrap_err().code(), "unknown_zone");
    }
}
