//! Notifications on a phone: telling the hub where they go, and reading what arrives.

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree},
    encoding::{AsBigEndian, EcPrivateKeyBin},
    hmac::{HMAC_SHA256, Key, sign},
};

use crate::{
    sdk_keys::{Keys, PushKeys, decode, encode, random, read},
    sdk_problem::{Problem, Result},
};

/// How the publisher's push service reaches this phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phone {
    /// The address of the push service.
    pub service: String,
    /// `apple` or `google`.
    pub platform: String,
    /// The name of the app at Apple or Google.
    pub app: String,
    /// What the system gave the app for this. Apple's as hexadecimal digits.
    pub token: String,
    /// For a development build on an iPhone.
    pub sandbox: bool,
}

/// What arrived, and from which hub. Show it as the README of `notifications` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub hub: String,
    pub json: String,
}

const SALT: usize = 16;
/// The size of a record and the length of the key that follows.
const HEADER: usize = 5;
const PUBLIC: usize = 65;
/// Apple and Google allow less.
const LARGEST: usize = 8 * 1024;

impl PushKeys {
    pub(crate) fn generate() -> Result<Self> {
        let private = PrivateKey::generate(&ECDH_P256).map_err(Problem::internal)?;
        let bytes: EcPrivateKeyBin<'_> = private.as_be_bytes().map_err(Problem::internal)?;
        Ok(Self { private: encode(bytes.as_ref()), auth: encode(&random::<16>()?), endpoint: None })
    }

    fn private(&self) -> Result<PrivateKey> {
        PrivateKey::from_private_key(&ECDH_P256, &decode(&self.private)?).map_err(Problem::internal)
    }

    /// For the hub.
    pub(crate) fn public(&self) -> Result<String> {
        Ok(encode(self.private()?.compute_public_key().map_err(Problem::internal)?.as_ref()))
    }

    /// As RFC 8291 says. `None` if it is from someone else, or damaged.
    fn open(&self, message: &[u8]) -> Option<String> {
        let (salt, rest) = message.split_at_checked(SALT)?;
        let (sender, record) = rest.get(HEADER..)?.split_at_checked(PUBLIC)?;
        let (private, auth) = (self.private().ok()?, decode(&self.auth).ok()?);
        let public = private.compute_public_key().ok()?;
        let peer = UnparsedPublicKey::new(&ECDH_P256, sender);
        let secret = agree(&private, peer, (), |secret| Ok(secret.to_vec())).ok()?;
        let about = [b"WebPush: info\0", public.as_ref(), sender, &[1]].concat();
        let start = hash(salt, &hash(&hash(&auth, &secret), &about));
        let key = hash(&start, b"Content-Encoding: aes128gcm\0\x01");
        let nonce = hash(&start, b"Content-Encoding: nonce\0\x01");
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key.get(..16)?).ok()?);
        let nonce = Nonce::try_assume_unique_for_key(nonce.get(..12)?).ok()?;
        let mut record = record.to_vec();
        let text = key.open_in_place(nonce, Aad::empty(), &mut record).ok()?;
        let end = text.iter().rposition(|byte| *byte != 0)?;
        let text = text.get(..end).filter(|_| text.get(end) == Some(&2))?;
        String::from_utf8(text.to_vec()).ok()
    }
}

fn hash(key: &[u8], text: &[u8]) -> Vec<u8> {
    sign(&Key::new(HMAC_SHA256, key), text).as_ref().to_vec()
}

/// Reads the `huxflux` of a message that arrived on a phone.
///
/// It needs no open `Sdk`, and waits for the keychain on the calling thread. If it fails, show a text of your own.
pub fn open_notification(keys: &dyn Keys, message: &str) -> Result<Notification> {
    let unreadable = || Problem::new("unreadable", "This notification isn't for a hub of this app.");
    if message.len() > LARGEST {
        return Err(unreadable());
    }
    let message = decode(message).map_err(|_| unreadable())?;
    let secrets = read(keys)?.ok_or_else(unreadable)?;
    // The sender can't be seen from outside, and a phone has only a few hubs.
    let mut hubs = secrets.hubs.iter();
    hubs.find_map(|(hub, saved)| {
        Some(Notification { hub: hub.clone(), json: saved.push.as_ref()?.open(&message)? })
    })
    .ok_or_else(unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in RFC 8291.
    #[test]
    fn messages_are_opened_as_the_standard_says() {
        let keys = PushKeys {
            private: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
            endpoint: None,
        };
        let public =
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        assert_eq!(keys.public().unwrap(), public);
        let message = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6T\
                       lzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4\
                       a-fN";
        let message = decode(message).unwrap();
        assert_eq!(keys.open(&message).as_deref(), Some("When I grow up, I want to be a watermelon"));
        for length in 0..message.len() {
            assert_eq!(keys.open(message.get(..length).unwrap()), None, "cut off after {length}");
        }
        assert_eq!(PushKeys::generate().unwrap().open(&message), None, "for another phone");
    }
}
