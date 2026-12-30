use std::fmt::{self, Write};

use sha2::{Digest, Sha256};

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
    fn a_token_is_new_each_time_and_never_shown() {
        let (one, other) = (Token::generate("agent").unwrap(), Token::generate("agent").unwrap());
        assert_ne!(one, other);
        assert!(one.reveal().starts_with("huxflux_agent_"));
        assert_eq!((one.reveal().len(), one.hash().len()), ("huxflux_agent_".len() + 64, 64));
        assert_eq!(one.hash(), hash_secret(one.reveal()));
        assert!(!format!("{one:?}").contains(one.reveal().trim_start_matches("huxflux_agent_")));
    }
}
