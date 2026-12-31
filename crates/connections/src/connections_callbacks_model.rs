//! Addresses that outside agents want to be called at when a request changes. Pure.

use axum::http::HeaderValue;
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, Result};
use serde::{Deserialize, Serialize};
use url::Url;

/// For one request.
pub(crate) const MOST_CALLBACKS: usize = 5;
const MOST_LETTERS: usize = 2000;
/// After the last one, the hub waits for the next change.
const WAITS_MS: [i64; 5] = [10_000, 60_000, 300_000, 1_800_000, 7_200_000];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCallback {
    pub id: Option<String>,
    pub url: String,
    pub proof: Proof,
}

/// Sent along with each call, so that the receiver knows who calls.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub token: Option<String>,
    /// For the `Authorization` header.
    pub scheme: Option<String>,
    pub credentials: Option<String>,
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Proof(..)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callback {
    pub connection: ConnectionId,
    pub request: OutsideRequestId,
    pub id: String,
    pub url: Url,
    pub(crate) proof: Proof,
    pub(crate) changes: i64,
    pub(crate) failures: usize,
}

impl NewCallback {
    /// Without an ID, it gets the one of the request, so that repeating this adds no second one.
    pub(crate) fn read(&self, connection: ConnectionId, request: OutsideRequestId) -> Result<Callback> {
        let wrong = |text| Error::invalid("invalid_callback", text);
        let id = self.id.clone().filter(|id| !id.is_empty()).unwrap_or_else(|| request.to_string());
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
        if id.len() > 100 || !id.chars().all(is_plain) {
            return Err(wrong("Use an ID of up to 100 letters, digits, dots, dashes and underscores."));
        }
        let proof = &self.proof;
        let words = [&proof.token, &proof.scheme, &proof.credentials].into_iter().flatten();
        let fits = |word: &String| word.len() <= MOST_LETTERS && HeaderValue::from_str(word).is_ok();
        if self.url.len() > MOST_LETTERS || !words.clone().all(fits) {
            return Err(wrong("The address, token or credentials can't be sent like this."));
        }
        if proof.scheme.as_ref().is_some_and(|scheme| scheme.is_empty() || scheme.contains(' ')) {
            return Err(wrong("The scheme is one word, such as Bearer."));
        }
        let url = Url::parse(&self.url).map_err(|_| wrong("The address is not a URL."))?;
        Ok(Callback { connection, request, id, url, proof: proof.clone(), changes: 0, failures: 0 })
    }
}

impl Proof {
    pub(crate) fn authorization(&self) -> Option<String> {
        let scheme = self.scheme.as_ref()?;
        Some(self.credentials.as_ref().map_or_else(|| scheme.clone(), |secret| format!("{scheme} {secret}")))
    }
}

/// How long to wait after so many failures in a row. `None` to give up.
pub(crate) fn wait_ms(failures: usize) -> Option<i64> {
    WAITS_MS.get(failures.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(id: Option<&str>, url: &str, proof: Proof) -> Result<Callback> {
        let new = NewCallback { id: id.map(Into::into), url: url.into(), proof };
        new.read(ConnectionId::generate(), OutsideRequestId::generate())
    }

    #[test]
    fn nothing_gets_into_a_header_or_path_that_does_not_belong_there() {
        let token = |token: &str| Proof { token: Some(token.into()), ..Proof::default() };
        let scheme = |scheme: &str| Proof { scheme: Some(scheme.into()), ..Proof::default() };
        let url = "https://a.dev/x";
        assert!(new(Some("one-1"), url, token("abc")).is_ok());
        let plain = new(None, url, Proof::default()).unwrap();
        assert_eq!(plain.id, plain.request.to_string());
        for wrong in [
            new(Some("a/b"), url, Proof::default()),
            new(Some(&"a".repeat(101)), url, Proof::default()),
            new(None, "a.dev", Proof::default()),
            new(None, url, token("a\r\nHost: b")),
            new(None, url, token(&"a".repeat(2001))),
            new(None, url, scheme("")),
            new(None, url, scheme("Bearer x")),
        ] {
            assert_eq!(wrong.unwrap_err().code(), "invalid_callback");
        }
    }

    #[test]
    fn a_secret_is_sent_but_never_logged() {
        let proof = Proof { token: None, scheme: Some("Bearer".into()), credentials: Some("secret".into()) };
        assert_eq!(proof.authorization().as_deref(), Some("Bearer secret"));
        assert_eq!(format!("{proof:?}"), "Proof(..)");
        assert_eq!(Proof::default().authorization(), None);
    }

    #[test]
    fn it_waits_longer_each_time_and_then_gives_up() {
        let waits: Vec<_> = (1..=5).map_while(wait_ms).collect();
        assert!(waits.len() == 5 && waits.is_sorted());
        assert_eq!((wait_ms(0), wait_ms(6)), (None, None));
    }
}
