//! Encrypts a message for one device, as RFC 8291 and RFC 8188 say. The push service can't read it.

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree},
    hkdf::{HKDF_SHA256, KeyType, Salt},
};
use huxflux_kernel::{Error, Result, random};

pub(crate) const PUBLIC_KEY: usize = 65;
pub(crate) const AUTH: usize = 16;
/// The whole message is one record.
const RECORD_SIZE: u32 = 4096;
/// Every message is filled up to one of these, so that its size says little about it.
const SIZES: [usize; 2] = [1024, 2816];
/// Says that this record is the last one.
const LAST: u8 = 2;

/// What a device gave to be reached with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceKeys {
    /// A P-256 public key.
    pub(crate) public: [u8; PUBLIC_KEY],
    pub(crate) auth: [u8; AUTH],
}

impl DeviceKeys {
    pub(crate) fn check(&self) -> Result<()> {
        let own = PrivateKey::generate(&ECDH_P256).map_err(broken)?;
        shared_secret(&own, &self.public).map(drop)
    }
}

pub(crate) fn encrypt(keys: &DeviceKeys, text: &[u8]) -> Result<Vec<u8>> {
    let own = PrivateKey::generate(&ECDH_P256).map_err(broken)?;
    let mut record = [text, &[LAST]].concat();
    if let Some(size) = SIZES.into_iter().find(|size| *size >= record.len()) {
        record.resize(size, 0);
    }
    encrypt_with(keys, record, &own, random()?)
}

fn encrypt_with(keys: &DeviceKeys, mut record: Vec<u8>, own: &PrivateKey, salt: [u8; 16]) -> Result<Vec<u8>> {
    let own_public = own.compute_public_key().map_err(broken)?;
    let secret = shared_secret(own, &keys.public)?;
    let info = [b"WebPush: info\0", keys.public.as_slice(), own_public.as_ref()];
    let input: [u8; 32] = derive(&keys.auth, &secret, &info)?;
    let key: [u8; 16] = derive(&salt, &input, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&salt, &input, &[b"Content-Encoding: nonce\0"])?;

    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).map_err(broken)?);
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut record)
        .map_err(broken)?;
    let id_length = u8::try_from(PUBLIC_KEY)?;
    Ok([&salt, RECORD_SIZE.to_be_bytes().as_slice(), &[id_length], own_public.as_ref(), &record].concat())
}

fn shared_secret(own: &PrivateKey, device: &[u8]) -> Result<Vec<u8>> {
    let invalid = || Error::invalid("invalid_address", "The device's public key is wrong.");
    agree(own, UnparsedPublicKey::new(&ECDH_P256, device), invalid(), |secret| Ok(secret.to_vec()))
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive<const N: usize>(salt: &[u8], input: &[u8], info: &[&[u8]]) -> Result<[u8; N]> {
    let mut output = [0; N];
    let key = Salt::new(HKDF_SHA256, salt).extract(input);
    key.expand(info, Length(N)).and_then(|bytes| bytes.fill(&mut output)).map_err(broken)?;
    Ok(output)
}

fn broken<E>(_: E) -> Error {
    Error::internal(std::io::Error::other("encryption failed"))
}

#[cfg(test)]
mod tests {
    use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};

    use super::*;

    fn bytes<const N: usize>(text: &str) -> [u8; N] {
        BASE64_URL_SAFE_NO_PAD.decode(text).unwrap().try_into().unwrap()
    }

    fn device() -> DeviceKeys {
        let public =
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        DeviceKeys { public: bytes(public), auth: bytes("BTBZMqHH6r4Tts7J_aSIgg") }
    }

    /// From section 5 of RFC 8291.
    #[test]
    fn it_encrypts_as_the_standard_does() {
        let own: [u8; 32] = bytes("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw");
        let own = PrivateKey::from_private_key(&ECDH_P256, &own).unwrap();
        let text = b"When I grow up, I want to be a watermelon";
        let encrypted = encrypt_with(
            &device(),
            [text.as_slice(), &[LAST]].concat(),
            &own,
            bytes("DGv6ra1nlYgDCS1FRnbzlw"),
        )
        .unwrap();
        let expected = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
        assert_eq!(BASE64_URL_SAFE_NO_PAD.encode(encrypted), expected);
    }

    #[test]
    fn the_same_text_looks_different_each_time() {
        let once = || encrypt(&device(), b"text").unwrap();
        assert_ne!(once(), once());
    }

    #[test]
    fn the_size_says_little() {
        let size = |length: usize| encrypt(&device(), &vec![b'x'; length]).unwrap().len();
        assert_eq!((size(0), size(1023)), (1126, 1126));
        assert_eq!((size(1024), size(2815)), (2918, 2918));
        assert_eq!(size(2816), 2919, "larger than any message of the hub");
    }

    #[test]
    fn a_wrong_key_is_noticed() {
        assert!(device().check().is_ok());
        let wrong = DeviceKeys { public: [4; PUBLIC_KEY], ..device() };
        assert_eq!(wrong.check().unwrap_err().code(), "invalid_address");
    }
}
