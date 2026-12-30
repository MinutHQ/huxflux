use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    digest::{SHA256, digest},
    hmac::{HMAC_SHA256, Key, sign},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use huxflux_kernel::{Error, Result, random};

pub(crate) type Hash = [u8; 32];

pub(crate) fn hash(parts: &[&[u8]]) -> Hash {
    let mut hash = [0; 32];
    hash.copy_from_slice(digest(&SHA256, &parts.concat()).as_ref());
    hash
}

/// Makes the addresses and encrypts what is saved. It is never in the database.
pub struct Secret {
    addresses: Key,
    tokens: LessSafeKey,
}

impl Secret {
    /// `text` is 32 random bytes as Base64.
    pub fn new(text: &str) -> anyhow::Result<Self> {
        let wrong = || anyhow::anyhow!("the secret has to be 32 random bytes as Base64");
        let secret: [u8; 32] =
            BASE64_STANDARD.decode(text.trim()).ok().and_then(|b| b.try_into().ok()).ok_or_else(wrong)?;
        let derive = |purpose: &[u8]| sign(&Key::new(HMAC_SHA256, &secret), purpose);
        let tokens = UnboundKey::new(&AES_256_GCM, derive(b"tokens").as_ref()).map_err(|_| wrong())?;
        let addresses = Key::new(HMAC_SHA256, derive(b"addresses").as_ref());
        Ok(Self { addresses, tokens: LessSafeKey::new(tokens) })
    }

    /// The same phone and hub always get the same one, and nobody else can work it out.
    pub(crate) fn address(&self, of: &impl serde::Serialize) -> Result<String> {
        Ok(BASE64_URL_SAFE_NO_PAD.encode(sign(&self.addresses, &serde_json::to_vec(of)?)))
    }

    /// Tells whether a file belongs to this secret, without giving it away.
    pub(crate) fn check(&self) -> anyhow::Result<String> {
        self.address(&"check").map_err(|error| anyhow::anyhow!("{error}"))
    }

    /// `belongs_to` keeps a token from being moved to another row.
    pub(crate) fn seal(&self, text: &str, belongs_to: &Hash) -> Result<Vec<u8>> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut sealed = text.as_bytes().to_vec();
        let unique = Nonce::assume_unique_for_key(nonce);
        let failed = |_| Error::internal(std::io::Error::other("encryption failed"));
        self.tokens.seal_in_place_append_tag(unique, Aad::from(belongs_to), &mut sealed).map_err(failed)?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    /// `None` if it was saved with another secret.
    pub(crate) fn open(&self, sealed: &[u8], belongs_to: &Hash) -> Option<String> {
        let (nonce, sealed) = sealed.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut sealed = sealed.to_vec();
        let text = self.tokens.open_in_place(nonce, Aad::from(belongs_to), &mut sealed).ok()?;
        String::from_utf8(text.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(byte: u8) -> Secret {
        Secret::new(&BASE64_STANDARD.encode([byte; 32])).unwrap()
    }

    #[test]
    fn a_saved_token_opens_only_with_its_secret_and_in_its_row() {
        let sealed = secret(1).seal("token", &[7; 32]).unwrap();
        assert!(!sealed.windows(5).any(|part| part == b"token"));
        assert_eq!(secret(1).open(&sealed, &[7; 32]).as_deref(), Some("token"));
        assert_eq!(secret(1).open(&sealed, &[8; 32]), None);
        assert_eq!(secret(2).open(&sealed, &[7; 32]), None);
        assert_eq!(secret(1).open(b"short", &[7; 32]), None);
    }

    #[test]
    fn an_address_says_nothing_and_needs_the_secret() {
        let address = secret(1).address(&"token").unwrap();
        assert_eq!(address.len(), 43);
        assert_eq!(address, secret(1).address(&"token").unwrap());
        assert_ne!(address, secret(2).address(&"token").unwrap());
        assert_ne!(address, secret(1).address(&"other").unwrap());
    }

    #[test]
    fn a_short_secret_is_refused() {
        assert!(Secret::new("").is_err() && Secret::new("c2hvcnQ=").is_err());
    }
}
