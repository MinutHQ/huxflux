//! How the hub shows a push service who it is, as RFC 8292 says.

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::{Error, Result};
use jiff::Timestamp;
use serde_json::json;
use url::Url;

/// Services accept at most 24 hours. This leaves room for a clock that is wrong.
const LIFETIME_S: i64 = 12 * 60 * 60;

/// The hub's own key. Devices accept notifications only from this one, so a new key means adding them again.
pub struct HubKey {
    pair: EcdsaKeyPair,
    /// Whom the push service can contact.
    contact: String,
}

impl HubKey {
    /// A new key to keep and to pass to `new`.
    pub fn generate() -> Result<Vec<u8>> {
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new());
        Ok(key.map_err(|_| broken("a key can't be made"))?.as_ref().to_vec())
    }

    /// `contact` is an address that starts with `https:` or `mailto:`.
    pub fn new(key: &[u8], contact: &str) -> Result<Self> {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, key);
        Ok(Self { pair: pair.map_err(|_| broken("the saved key is damaged"))?, contact: contact.into() })
    }

    pub(crate) fn public(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(self.pair.public_key())
    }

    /// The content of the `Authorization` header.
    pub(crate) fn authorize(&self, service: &Url, now: Timestamp) -> Result<String> {
        let encode = |value: serde_json::Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let claims = json!({
            "aud": service.origin().ascii_serialization(),
            "exp": now.as_second() + LIFETIME_S,
            "sub": self.contact,
        });
        let signed = format!("{}.{}", encode(json!({ "typ": "JWT", "alg": "ES256" })), encode(claims));
        let signature = self.pair.sign(&SystemRandom::new(), signed.as_bytes());
        let signature = BASE64_URL_SAFE_NO_PAD.encode(signature.map_err(|_| broken("signing failed"))?);
        Ok(format!("vapid t={signed}.{signature}, k={}", self.public()))
    }
}

fn broken(what: &'static str) -> Error {
    Error::internal(std::io::Error::other(what))
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_push_service_can_check_who_sends() {
        let key = HubKey::new(&HubKey::generate().unwrap(), "https://example.com").unwrap();
        let service = Url::parse("https://push.example:8443/send/secret").unwrap();
        let header = key.authorize(&service, Timestamp::from_second(1000).unwrap()).unwrap();
        let (token, public) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let decode = |text: &str| BASE64_URL_SAFE_NO_PAD.decode(text).unwrap();
        let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, decode(public));
        public.verify(signed.as_bytes(), &decode(signature)).unwrap();
        let claims: Value = serde_json::from_slice(&decode(signed.split_once('.').unwrap().1)).unwrap();
        let expected =
            json!({ "aud": "https://push.example:8443", "exp": 44_200, "sub": "https://example.com" });
        assert_eq!(claims, expected, "and never the address of the device");
    }

    #[test]
    fn a_damaged_key_is_an_error() {
        assert!(HubKey::new(b"x", "https://example.com").is_err());
    }
}
