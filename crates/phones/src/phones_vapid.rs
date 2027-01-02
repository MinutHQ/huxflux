//! Which hub sends, as RFC 8292 says.

use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::{Deserialize, de::DeserializeOwned};

/// The standard's limit. Ten minutes more for clocks that are wrong.
const LONGEST_S: i64 = 24 * 60 * 60 + 600;
pub(crate) const PUBLIC_KEY: usize = 65;

#[derive(Deserialize)]
struct Header {
    alg: String,
}

#[derive(Deserialize)]
struct Claims {
    aud: String,
    exp: i64,
}

pub(crate) fn public_key(text: &str) -> Option<[u8; PUBLIC_KEY]> {
    let key: [u8; PUBLIC_KEY] = decode(text)?.try_into().ok()?;
    key.starts_with(&[4]).then_some(key)
}

/// Whether the owner of `key` signed this for the service at `origin`.
pub(crate) fn is_from(authorization: &str, key: &[u8], origin: &str, now_s: i64) -> bool {
    check(authorization, key, origin, now_s).is_some()
}

fn check(authorization: &str, key: &[u8], origin: &str, now_s: i64) -> Option<()> {
    let (scheme, fields) = authorization.trim().split_once(' ')?;
    let field = |name: &str| {
        fields.split(',').find_map(|field| {
            let (found, value) = field.trim().split_once('=')?;
            (found == name).then(|| value.trim_matches('"'))
        })
    };
    let (token, shown) = (field("t")?, field("k")?);
    let (signed, signature) = token.rsplit_once('.')?;
    let (header, claims) = signed.split_once('.')?;
    let is_right = scheme.eq_ignore_ascii_case("vapid")
        && public_key(shown)?.as_slice() == key
        && json::<Header>(header)?.alg == "ES256";
    let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key);
    public.verify(signed.as_bytes(), &decode(signature)?).ok()?;
    let claims: Claims = json(claims)?;
    let is_for_here = claims.aud == origin && claims.exp > now_s && claims.exp <= now_s + LONGEST_S;
    (is_right && is_for_here).then_some(())
}

fn json<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_slice(&decode(text)?).ok()
}

fn decode(text: &str) -> Option<Vec<u8>> {
    BASE64_URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
    };

    use super::*;

    const HERE: &str = "https://push.example.com";

    fn signed(pair: &EcdsaKeyPair, header: &str, aud: &str, exp: i64) -> String {
        let claims = format!(r#"{{"aud":"{aud}","exp":{exp},"sub":"https://example.com"}}"#);
        let signed = [header, claims.as_str()].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part)).join(".");
        let signature = pair.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
        let encode = |bytes: &[u8]| BASE64_URL_SAFE_NO_PAD.encode(bytes);
        format!("vapid t={signed}.{}, k={}", encode(signature.as_ref()), encode(pair.public_key().as_ref()))
    }

    #[test]
    fn only_a_fresh_signature_of_this_hub_for_this_service_counts() {
        let new = || EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
        let (hub, other) = (new(), new());
        let key = hub.public_key().as_ref();
        let es256 = r#"{"typ":"JWT","alg":"ES256"}"#;
        let right = signed(&hub, es256, HERE, 1000);
        assert!(is_from(&right, key, HERE, 999));
        // Others write the same header with quotes and in another order.
        let (token, shown) = right.strip_prefix("vapid ").unwrap().split_once(", ").unwrap();
        let quoted = format!("Vapid {},{}", shown.replace("k=", "k=\"") + "\"", token);
        assert!(is_from(&quoted, key, HERE, 999), "{quoted}");

        let foreign = signed(&other, es256, HERE, 1000);
        let (_, foreign_key) = foreign.split_once(", ").unwrap();
        for (wrong, why) in [
            (foreign.clone(), "another hub"),
            (
                format!("vapid {}, {shown}", foreign.split_once(", ").unwrap().0.replace("vapid ", "")),
                "its name only",
            ),
            (format!("vapid {token}, {foreign_key}"), "a key that doesn't fit"),
            (signed(&hub, es256, "https://other.example.com", 1000), "another service"),
            (signed(&hub, es256, HERE, 999), "too old"),
            (signed(&hub, es256, HERE, 999 + LONGEST_S + 1), "too long"),
            (signed(&hub, r#"{"alg":"none"}"#, HERE, 1000), "another way to sign"),
            (right.replace("vapid", "Bearer"), "another scheme"),
            (String::new(), "nothing"),
        ] {
            assert!(!is_from(&wrong, key, HERE, 999), "{why}");
        }
    }
}
