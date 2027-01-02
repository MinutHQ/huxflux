use std::{fmt, str::FromStr};

use huxflux_kernel::{Account, ParseIdError};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// A harness with one of its accounts. Each has its own conversations and its own usage limit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seat {
    pub harness: String,
    pub account: Account,
}

impl fmt::Display for Seat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.account {
            // As it was saved before there were accounts.
            Account::First => formatter.write_str(&self.harness),
            account @ Account::Added(_) => write!(formatter, "{} {account}", self.harness),
        }
    }
}

impl FromStr for Seat {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, ParseIdError> {
        let (harness, account) = match text.split_once(' ') {
            Some((harness, account)) => (harness, account.parse()?),
            None => (text, Account::First),
        };
        Ok(Self { harness: harness.into(), account })
    }
}

impl Serialize for Seat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Seat {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::AccountId;

    use super::*;

    #[test]
    fn what_was_saved_before_accounts_is_the_first_one() {
        let first = Seat { harness: "claude".into(), account: Account::First };
        assert_eq!("claude".parse(), Ok(first.clone()));
        assert_eq!(first.to_string(), "claude");
        let other = Seat { account: Account::Added(AccountId::generate()), ..first };
        assert_eq!(other.to_string().parse(), Ok(other));
        assert!("claude work".parse::<Seat>().is_err());
    }
}
