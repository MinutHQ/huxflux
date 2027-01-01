use std::fmt;

use serde::{Deserialize, Serialize};

/// Before it ends, so that a request that takes a while still counts.
const MARGIN_MS: i64 = 60_000;

/// What opens a server. Encrypted in the database, and in nothing that is printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub token: String,
    /// `None` for a token that the user pasted.
    pub renewal: Option<Renewal>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renewal {
    pub refresh_token: Option<String>,
    pub ends_at_ms: i64,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials")
    }
}

impl Credentials {
    pub fn pasted(token: String) -> Self {
        Self { token, renewal: None }
    }

    /// What to renew it with, if it has ended or soon will.
    pub fn due(&self, now_ms: i64) -> Option<(&Renewal, &str)> {
        let renewal = self.renewal.as_ref().filter(|renewal| renewal.ends_at_ms - MARGIN_MS <= now_ms)?;
        Some((renewal, renewal.refresh_token.as_deref()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sign_in_that_ends_is_renewed_and_nothing_is_printed() {
        let pasted = Credentials::pasted("secret".into());
        assert!(pasted.due(i64::MAX).is_none());
        let renewal = Renewal {
            refresh_token: Some("again".into()),
            ends_at_ms: 100_000,
            token_endpoint: "https://a.example/token".into(),
            revocation_endpoint: None,
        };
        let signed_in = Credentials { renewal: Some(renewal.clone()), ..pasted };
        assert!(signed_in.due(39_999).is_none());
        assert_eq!(signed_in.due(40_000).unwrap().1, "again");
        assert_eq!(format!("{signed_in:?}"), "Credentials");
        let last = Renewal { refresh_token: None, ..renewal };
        assert!(Credentials { renewal: Some(last), ..signed_in }.due(i64::MAX).is_none());
    }
}
