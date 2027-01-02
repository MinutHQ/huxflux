//! Tokens that the relay signs, so that it has to remember nothing until somebody has signed in.

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign, verify};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::Result;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// What a token is for. One kind never passes for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Purpose {
    /// Opens the relay for an hour.
    Access,
    /// Lets the device that wants to sign in ask whether it happened.
    Device,
    /// In the address that the person opens.
    Request,
    /// In the browser, while the person is at the identity provider.
    Browser,
}

pub(crate) struct Tokens(Key);

#[derive(Serialize, Deserialize)]
struct Signed<T> {
    #[serde(rename = "p")]
    purpose: Purpose,
    #[serde(rename = "e")]
    ends_at_ms: i64,
    #[serde(rename = "c")]
    content: T,
}

impl Tokens {
    pub(crate) fn new(secret: &[u8; 32]) -> Self {
        Self(Key::new(HMAC_SHA256, secret))
    }

    pub(crate) fn sign(&self, purpose: Purpose, content: impl Serialize, ends_at_ms: i64) -> Result<String> {
        let content =
            BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(&Signed { purpose, ends_at_ms, content })?);
        let signature = BASE64_URL_SAFE_NO_PAD.encode(sign(&self.0, content.as_bytes()));
        Ok(format!("{content}.{signature}"))
    }

    /// `None` if it is not from this relay, for something else, or too old.
    pub(crate) fn read<T: DeserializeOwned>(&self, purpose: Purpose, token: &str, now: i64) -> Option<T> {
        let (content, signature) = token.split_once('.')?;
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
        verify(&self.0, content.as_bytes(), &signature).ok()?;
        let content = BASE64_URL_SAFE_NO_PAD.decode(content).ok()?;
        let signed: Signed<T> = serde_json::from_slice(&content).ok()?;
        (signed.purpose == purpose && signed.ends_at_ms > now).then_some(signed.content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_only_for_its_purpose_its_time_and_its_relay() {
        let tokens = Tokens::new(&[1; 32]);
        let token = tokens.sign(Purpose::Device, 7, 100).unwrap();
        assert_eq!(tokens.read(Purpose::Device, &token, 99), Some(7));
        assert_eq!(tokens.read::<i64>(Purpose::Device, &token, 100), None);
        assert_eq!(tokens.read::<i64>(Purpose::Access, &token, 99), None);
        assert_eq!(Tokens::new(&[2; 32]).read::<i64>(Purpose::Device, &token, 99), None);
        let (content, signature) = token.split_once('.').unwrap();
        let other = tokens.sign(Purpose::Device, 8, 100).unwrap();
        let other = other.split_once('.').unwrap().0;
        for wrong in [format!("{other}.{signature}"), format!("{content}."), content.into(), String::new()] {
            assert_eq!(tokens.read::<i64>(Purpose::Device, &wrong, 99), None, "{wrong}");
        }
    }
}
