use std::{fmt, str::FromStr, sync::Arc};

use aws_lc_rs::signature::Ed25519KeyPair;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::{Error, Result};
use rustls::{
    crypto::aws_lc_rs::sign::any_eddsa_type,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    sign::CertifiedKey,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const LENGTH: usize = 32;
/// How an Ed25519 key starts when it is written with its type, as RFC 8410 says.
const TYPE: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];

/// Who an app or a hub is. Public, and never changes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(try_from = "String", into = "String")]
#[schema(value_type = String)]
pub struct PublicKey([u8; LENGTH]);

impl PublicKey {
    pub(crate) fn from_der(der: &[u8]) -> Option<Self> {
        Some(Self(der.strip_prefix(TYPE.as_slice())?.try_into().ok()?))
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&BASE64_URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({self})")
    }
}

impl FromStr for PublicKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let key = BASE64_URL_SAFE_NO_PAD.decode(text).ok().and_then(|bytes| bytes.try_into().ok());
        key.map(Self).ok_or_else(|| Error::invalid("invalid_key", "This is not a public key."))
    }
}

impl TryFrom<String> for PublicKey {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<PublicKey> for String {
    fn from(key: PublicKey) -> Self {
        key.to_string()
    }
}

/// The private key of an app or a hub. It never leaves its device.
#[derive(Clone)]
pub struct Identity {
    pub(crate) key: Arc<CertifiedKey>,
    pub(crate) public: PublicKey,
}

impl Identity {
    /// A new private key to keep and to pass to `new`.
    pub fn generate() -> Result<Vec<u8>> {
        let key = Ed25519KeyPair::generate().and_then(|key| key.to_pkcs8()).map_err(|_| broken())?;
        Ok(key.as_ref().to_vec())
    }

    pub fn new(private: &[u8]) -> Result<Self> {
        let key = any_eddsa_type(&PrivatePkcs8KeyDer::from(private)).map_err(Error::internal)?;
        let der = key.public_key().ok_or_else(broken)?;
        let public = PublicKey::from_der(&der).ok_or_else(broken)?;
        // A bare key takes the place of a certificate, as RFC 7250 says.
        let key = CertifiedKey::new(vec![CertificateDer::from(der.to_vec())], key);
        Ok(Self { key: Arc::new(key), public })
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }
}

/// Without the private key, so it can't reach a log.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Identity({})", self.public)
    }
}

fn broken() -> Error {
    Error::internal(std::io::Error::other("the saved key is damaged"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_can_be_saved_and_shared_as_text() {
        let private = Identity::generate().unwrap();
        let (one, same) = (Identity::new(&private).unwrap(), Identity::new(&private).unwrap());
        assert_eq!(one.public(), same.public());
        let text = one.public().to_string();
        assert_eq!((text.len(), text.parse::<PublicKey>().unwrap()), (43, one.public()));
        assert_ne!(Identity::new(&Identity::generate().unwrap()).unwrap().public(), one.public());
        assert!(Identity::new(b"x").is_err() && "x".parse::<PublicKey>().is_err());
        assert_eq!(format!("{one:?}"), format!("Identity({text})"));
    }
}
