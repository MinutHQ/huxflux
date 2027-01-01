use std::{borrow::Cow, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use utoipa::openapi::{ObjectBuilder, RefOr, Schema, Type};

use crate::{AccountId, ParseIdError};

const FIRST: &str = "first";

/// Which login of a harness on a machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Account {
    /// The one that the user already has there, at its normal place. Huxflux has no more than a name for it.
    #[default]
    First,
    /// One that Huxflux made a folder for.
    Added(AccountId),
}

impl fmt::Display for Account {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::First => formatter.write_str(FIRST),
            Self::Added(id) => id.fmt(formatter),
        }
    }
}

impl FromStr for Account {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, ParseIdError> {
        if text == FIRST { Ok(Self::First) } else { text.parse().map(Self::Added) }
    }
}

impl Serialize for Account {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Account {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Cow::<'de, str>::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

impl utoipa::PartialSchema for Account {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .pattern(Some("^(first|acc_[0-9a-f]{32})$"))
            .description(Some(
                "Which login of a coding agent on a machine: `first` for the one that was already there, or the ID of \
                 one that was added.",
            ))
            .into()
    }
}

impl utoipa::ToSchema for Account {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_as_it_was_written() {
        for account in [Account::First, Account::Added(AccountId::generate())] {
            assert_eq!(account.to_string().parse(), Ok(account));
            let text = serde_json::to_string(&account).unwrap();
            assert_eq!(serde_json::from_str::<Account>(&text).unwrap(), account);
        }
        for bad in ["", "First", "../first", "agt_0190163d8694739bbda1e0d0f7ad3ee7"] {
            assert!(bad.parse::<Account>().is_err(), "{bad}");
        }
    }
}
