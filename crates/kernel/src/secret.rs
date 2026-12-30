use std::fmt::{self, Write};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::{Error, Result};

/// The secret of one device or agent. Save only its hash.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// The start lets secret scanners recognise one that leaked.
    pub fn generate(kind: &str) -> Result<Self> {
        Ok(Self(format!("huxflux_{kind}_{}", hex(&random::<32>()?))))
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }

    pub fn hash(&self) -> String {
        hash_secret(&self.0)
    }
}

/// One that was generated before.
impl From<String> for Token {
    fn from(text: String) -> Self {
        Self(text)
    }
}

/// Never shows the token, so it can't reach a log.
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

const LONGEST_KEY: usize = 4096;

/// A key that the user gave the hub for a service. It can't be serialized, so no answer or event can have it.
#[derive(Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(try_from = "String")]
#[schema(value_type = String, format = Password)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ApiKey {
    type Error = Error;

    /// Anything else can't be sent in a header.
    fn try_from(text: String) -> Result<Self> {
        let text = text.trim();
        if text.is_empty() || text.len() > LONGEST_KEY || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Error::invalid("invalid_key", "This doesn't look like a key."));
        }
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// Only for secrets that nobody could guess.
pub fn hash_secret(secret: &str) -> String {
    hex(&Sha256::digest(secret))
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(Error::internal)?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_never_shown_also_not_when_it_is_wrong() {
        let key = ApiKey::try_from(" lin_secret\n".to_owned()).unwrap();
        assert_eq!((key.reveal(), format!("{key:?}").as_str()), ("lin_secret", "ApiKey(…)"));
        for wrong in ["", " ", "two secret", "secret\nX-Header: 1", "sécret"] {
            let error = serde_json::from_value::<ApiKey>(wrong.into()).unwrap_err();
            assert!(!error.to_string().contains("cret"), "{error}");
        }
    }

    #[test]
    fn a_token_is_new_each_time_and_never_shown() {
        let (one, other) = (Token::generate("agent").unwrap(), Token::generate("agent").unwrap());
        assert_ne!(one, other);
        assert!(one.reveal().starts_with("huxflux_agent_"));
        assert_eq!((one.reveal().len(), one.hash().len()), ("huxflux_agent_".len() + 64, 64));
        assert_eq!(one.hash(), hash_secret(one.reveal()));
        assert!(!format!("{one:?}").contains(one.reveal().trim_start_matches("huxflux_agent_")));
    }
}
