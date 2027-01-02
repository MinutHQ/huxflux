//! Signed tokens, which is how both platforms learn who sends.

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::KeyPair as RsaKey,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, RSA_PKCS1_SHA256},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use huxflux_kernel::{Error, Result};
use serde_json::Value;

pub(crate) enum SigningKey {
    Es256(EcdsaKeyPair),
    Rs256(RsaKey),
}

impl SigningKey {
    /// `None` if it isn't a private key of this kind.
    pub(crate) fn es256(pem: &str) -> Option<Self> {
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &from_pem(pem)?);
        key.ok().map(Self::Es256)
    }

    pub(crate) fn rs256(pem: &str) -> Option<Self> {
        RsaKey::from_pkcs8(&from_pem(pem)?).ok().map(Self::Rs256)
    }

    pub(crate) fn sign(&self, header: &Value, claims: &Value) -> Result<String> {
        let encode = |value: &Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", encode(header), encode(claims));
        let failed = |_| Error::internal(std::io::Error::other("signing failed"));
        let signature = match self {
            Self::Es256(key) => {
                key.sign(&SystemRandom::new(), signed.as_bytes()).map_err(failed)?.as_ref().to_vec()
            }
            Self::Rs256(key) => {
                let mut signature = vec![0; key.public_modulus_len()];
                key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut signature)
                    .map_err(failed)?;
                signature
            }
        };
        Ok(format!("{signed}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature)))
    }
}

fn from_pem(text: &str) -> Option<Vec<u8>> {
    let (_, rest) = text.split_once("-----BEGIN PRIVATE KEY-----")?;
    let (content, _) = rest.split_once("-----END PRIVATE KEY-----")?;
    let content: String = content.split_whitespace().collect();
    BASE64_STANDARD.decode(content).ok()
}
